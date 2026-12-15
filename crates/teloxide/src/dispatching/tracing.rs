use super::UpdateHandler;

use dptree::{
    di::{Asyncify, Injectable},
    prelude::DependencyMap,
    HandlerSignature, Type,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    panic::Location,
    sync::Arc,
};
use tracing::{Instrument, Span};

pub trait UpdateHandlerTracingExt<E> {
    /// Returns an `UpdateHandler` wrapped in an async span.
    ///
    /// On delivered updates, the span factory runs before the wrapped handler
    /// and its filters. The wrapper includes the factory's dependency
    /// requirements and preserves the wrapped handler's update subscription.
    fn instrument_with_async<F, FnArgs>(self, f: F) -> Self
    where
        F: Injectable<Span, FnArgs> + Send + Sync + 'static;

    /// Returns an `UpdateHandler` wrapped in a span.
    ///
    /// On delivered updates, the factory runs before the wrapped handler's
    /// filters. The wrapper preserves the wrapped handler's update
    /// subscription.
    fn instrument_with<F, FnArgs>(self, f: F) -> Self
    where
        Asyncify<F>: Injectable<Span, FnArgs> + Send + Sync + 'static;
}

impl<E: 'static> UpdateHandlerTracingExt<E> for UpdateHandler<E> {
    fn instrument_with_async<F, FnArgs>(self, f: F) -> UpdateHandler<E>
    where
        F: Injectable<Span, FnArgs> + Send + Sync + 'static,
    {
        let signature = prepend_factory_requirements(self.sig(), F::obligations());
        let description = self.description().clone();
        let f = Arc::new(f);

        dptree::from_fn_with_description(
            description,
            move |deps: DependencyMap, cont| {
                let self_c = self.clone();
                let f = Arc::clone(&f);

                async move {
                    let f = f.inject(&deps);
                    let span = f().await;
                    drop(f);

                    self_c.execute(deps, cont).instrument(span).await
                }
            },
            signature,
        )
    }

    fn instrument_with<F, FnArgs>(self, f: F) -> Self
    where
        Asyncify<F>: Injectable<Span, FnArgs> + Send + Sync + 'static,
    {
        self.instrument_with_async(Asyncify(f))
    }
}

// The factory executes first, does not alter dependency bindings, and cannot
// consume the continuation. Keep the wrapped handler's public effects.
fn prepend_factory_requirements(
    inner: &HandlerSignature,
    mut obligations: BTreeMap<Type, &'static Location<'static>>,
) -> HandlerSignature {
    match inner {
        HandlerSignature::Entry => HandlerSignature::Other {
            obligations,
            guaranteed_outcomes: BTreeSet::new(),
            conditional_outcomes: BTreeSet::new(),
            continues: true,
        },
        HandlerSignature::Other {
            obligations: inner_obligations,
            guaranteed_outcomes,
            conditional_outcomes,
            continues,
        } => {
            for (ty, location) in inner_obligations {
                obligations.entry(*ty).or_insert(*location);
            }
            HandlerSignature::Other {
                obligations,
                guaranteed_outcomes: guaranteed_outcomes.clone(),
                conditional_outcomes: conditional_outcomes.clone(),
                continues: *continues,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{dispatching::handler_description::DpHandlerDescription, types::AllowedUpdate};
    use dptree::deps;
    use std::{
        ops::ControlFlow,
        panic::{catch_unwind, AssertUnwindSafe},
        sync::atomic::{AtomicUsize, Ordering},
    };

    #[tokio::test]
    async fn wrapper_requires_inner_and_factory_dependencies() {
        let handler: UpdateHandler<()> = dptree::endpoint(|_: u32| async { Ok(()) });
        let handler = handler.instrument_with(|_: bool| Span::none());
        for env in [deps![], deps![true], deps![9_u32]] {
            assert!(catch_unwind(AssertUnwindSafe(|| {
                dptree::type_check(handler.sig(), &env, &[]);
            }))
            .is_err());
        }
        let env = deps![true, 9_u32];
        dptree::type_check(handler.sig(), &env, &[]);
        assert!(matches!(handler.sig(), HandlerSignature::Other { continues: false, .. }));
        assert_eq!(handler.dispatch(env).await, ControlFlow::Break(Ok(())));
    }

    #[tokio::test]
    async fn wrapper_preserves_projected_dependencies_and_entry() {
        let handler: UpdateHandler<()> = dptree::map(|| 9_u32);
        let handler = handler.instrument_with(Span::none).endpoint(|v: u32| async move {
            assert_eq!(v, 9);
            Ok(())
        });
        dptree::type_check(handler.sig(), &deps![], &[]);
        assert_eq!(handler.dispatch(deps![]).await, ControlFlow::Break(Ok(())));

        let handler: UpdateHandler<()> = dptree::entry();
        let handler = handler.instrument_with(|_: bool| Span::none()).endpoint(|| async { Ok(()) });
        let env = deps![true];
        dptree::type_check(handler.sig(), &env, &[]);
        assert_eq!(handler.dispatch(env).await, ControlFlow::Break(Ok(())));
    }

    #[tokio::test]
    async fn wrapper_preserves_conditional_projection_in_chain_and_branch() {
        let projected = Type::of::<u32>();
        let handler: UpdateHandler<()> = dptree::from_fn_with_description(
            DpHandlerDescription::of(AllowedUpdate::Message),
            |mut deps, cont| async move {
                if *deps.get::<bool>() {
                    deps.insert(9_u32);
                    cont(deps).await
                } else {
                    ControlFlow::Continue(deps)
                }
            },
            HandlerSignature::Other {
                obligations: [(Type::of::<bool>(), Location::caller())].into(),
                guaranteed_outcomes: BTreeSet::new(),
                conditional_outcomes: [projected].into(),
                continues: true,
            },
        );
        let wrapped = handler.instrument_with(Span::none);
        let HandlerSignature::Other { guaranteed_outcomes, conditional_outcomes, .. } =
            wrapped.sig()
        else {
            panic!("wrapper signature");
        };
        assert!(!guaranteed_outcomes.contains(&projected));
        assert_eq!(conditional_outcomes, &BTreeSet::from([projected]));

        let chained = wrapped.endpoint(|v: u32| async move {
            assert_eq!(v, 9);
            Ok(())
        });
        // The fork treats conditional outputs as insufficient to discharge
        // caller obligations. The wrapper must preserve that distinction.
        assert!(catch_unwind(AssertUnwindSafe(|| {
            dptree::type_check(chained.sig(), &deps![true], &[]);
        }))
        .is_err());
        dptree::type_check(chained.sig(), &deps![true, 5_u32], &[]);
        let ControlFlow::Continue(restored) = chained.dispatch(deps![false, 5_u32]).await else {
            panic!("declined projection must continue");
        };
        assert_eq!(*restored.get::<u32>(), 5);
        assert_eq!(chained.dispatch(deps![true, 5_u32]).await, ControlFlow::Break(Ok(())));

        let branched = dptree::filter(|| true).branch(chained).endpoint(
            |project: bool, value: u32| async move {
                assert!(!project, "only the rejected projection reaches the fallback");
                assert_eq!(value, 5, "the fallback sees the original binding");
                Ok(())
            },
        );
        dptree::type_check(branched.sig(), &deps![true, 5_u32], &[]);
        for project in [false, true] {
            assert_eq!(branched.dispatch(deps![project, 5_u32]).await, ControlFlow::Break(Ok(())));
        }
    }

    #[tokio::test]
    async fn factory_requirement_precedes_shared_and_inner_produced_types() {
        let ty = Type::of::<u32>();
        let inner: UpdateHandler<()> = dptree::endpoint(|v: u32| async move {
            assert_eq!(v, 7);
            Ok(())
        });
        let HandlerSignature::Other { obligations, .. } = inner.sig() else {
            panic!("endpoint signature");
        };
        let inner_location = obligations[&ty];
        let wrapped = inner.instrument_with(|v: u32| {
            assert_eq!(v, 7);
            Span::none()
        });
        let HandlerSignature::Other { obligations, .. } = wrapped.sig() else {
            panic!("wrapper signature");
        };
        assert_eq!(obligations.len(), 1);
        assert_ne!(obligations[&ty], inner_location, "the first consumer owns the diagnostic");
        dptree::type_check(wrapped.sig(), &deps![7_u32], &[]);
        assert_eq!(wrapped.dispatch(deps![7_u32]).await, ControlFlow::Break(Ok(())));

        let projected: UpdateHandler<()> = dptree::map(|| 9_u32);
        let projected = projected
            .endpoint(|v: u32| async move {
                assert_eq!(v, 9);
                Ok(())
            })
            .instrument_with(|v: u32| {
                assert_eq!(v, 7);
                Span::none()
            });
        assert!(catch_unwind(AssertUnwindSafe(|| {
            dptree::type_check(projected.sig(), &deps![], &[]);
        }))
        .is_err());
        dptree::type_check(projected.sig(), &deps![7_u32], &[]);
        assert_eq!(projected.dispatch(deps![7_u32]).await, ControlFlow::Break(Ok(())));
    }

    fn rejecting_message_handler(calls: Arc<AtomicUsize>) -> UpdateHandler<()> {
        dptree::filter_with_description(
            DpHandlerDescription::of(AllowedUpdate::Message),
            move || {
                assert_eq!(calls.load(Ordering::SeqCst), 1, "the factory runs before the filter");
                false
            },
        )
        .endpoint(|_: u32| async { Ok(()) })
    }

    async fn assert_message_interest_and_dependencies(handler: UpdateHandler<()>) {
        assert_eq!(handler.description().allowed_updates(), vec![AllowedUpdate::Message]);
        for env in [deps![], deps![true], deps![9_u32]] {
            assert!(catch_unwind(AssertUnwindSafe(|| {
                dptree::type_check(handler.sig(), &env, &[]);
            }))
            .is_err());
        }
        let env = deps![true, 9_u32];
        dptree::type_check(handler.sig(), &env, &[]);
        assert!(handler.dispatch(env).await.is_continue());
    }

    #[tokio::test]
    async fn sync_factory_keeps_message_interest_and_runs_before_filter() {
        let calls = Arc::new(AtomicUsize::new(0));
        let handler =
            rejecting_message_handler(Arc::clone(&calls)).instrument_with(move |_: bool| {
                calls.fetch_add(1, Ordering::SeqCst);
                Span::none()
            });
        assert_message_interest_and_dependencies(handler).await;
    }

    #[tokio::test]
    async fn async_factory_keeps_message_interest_and_runs_before_filter() {
        let calls = Arc::new(AtomicUsize::new(0));
        let handler =
            rejecting_message_handler(Arc::clone(&calls)).instrument_with_async(move |_: bool| {
                let calls = Arc::clone(&calls);
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Span::none()
                }
            });
        assert_message_interest_and_dependencies(handler).await;
    }
    #[tokio::test]
    async fn wrapper_cancellation_drops_factory_and_handler_futures() {
        #[derive(Default)]
        struct FutureProbe {
            entries: AtomicUsize,
            drops: AtomicUsize,
        }

        impl FutureProbe {
            fn enter(self: Arc<Self>) -> DropProbe {
                self.entries.fetch_add(1, Ordering::SeqCst);
                DropProbe(self)
            }

            fn counts(&self) -> (usize, usize) {
                (self.entries.load(Ordering::SeqCst), self.drops.load(Ordering::SeqCst))
            }
        }

        struct DropProbe(Arc<FutureProbe>);

        impl Drop for DropProbe {
            fn drop(&mut self) {
                self.0.drops.fetch_add(1, Ordering::SeqCst);
            }
        }

        for factory_pending in [true, false] {
            let handler_probe = Arc::new(FutureProbe::default());
            let handler_calls = Arc::clone(&handler_probe);
            let handler: UpdateHandler<()> = dptree::endpoint(move |_: u32| {
                let calls = Arc::clone(&handler_calls);
                async move {
                    let _entered = calls.enter();
                    std::future::pending::<Result<(), ()>>().await
                }
            });
            let factory_probe = Arc::new(FutureProbe::default());
            let factory_calls = Arc::clone(&factory_probe);
            let handler = if factory_pending {
                handler.instrument_with_async(move |_: bool| {
                    let calls = Arc::clone(&factory_calls);
                    async move {
                        let _entered = calls.enter();
                        std::future::pending::<Span>().await
                    }
                })
            } else {
                handler.instrument_with(move |_: bool| {
                    let _entered = Arc::clone(&factory_calls).enter();
                    Span::none()
                })
            };

            let mut dispatch = Box::pin(handler.dispatch(deps![true, 9_u32]));
            assert!(futures::poll!(&mut dispatch).is_pending());
            let handler_started = usize::from(!factory_pending);
            assert_eq!(factory_probe.counts(), (1, handler_started));
            assert_eq!(handler_probe.counts(), (handler_started, 0));

            // Keep the handler alive: probes belong to this dispatch,
            // not the dependency-injection closures stored in the handler.
            drop(dispatch);
            assert_eq!(factory_probe.counts(), (1, 1));
            assert_eq!(handler_probe.counts(), (handler_started, handler_started));
        }
    }
}
