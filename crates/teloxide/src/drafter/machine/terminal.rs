use std::sync::atomic::Ordering;

use tokio::{sync::oneshot, time::Instant};

use super::{
    acquire_request_context, await_terminal_call, checked_timer_deadline, complete_optional_permit,
    request_scheduler_enabled, split_request_context, terminal_delivery_certainty,
    wait_for_terminal_permit, DeliveryCertainty, DraftAbortError, DraftCommitError,
    DraftFinishError, DraftFlushError, DrafterBackend, DrafterErrorClass, DrafterErrorDisposition,
    DrafterEventKind, DrafterOperation, DrafterPermitCompletion, DrafterPriority,
    DrafterRateLimiter, DrafterTerminalOutcome, PreviewSource, TerminalCall, TerminalFailure,
    TerminalOutcome, TerminalWait, Worker,
};

impl<S, B, L> Worker<S, B, L>
where
    S: PreviewSource,
    B: DrafterBackend<Preview = S::Preview>,
    L: DrafterRateLimiter,
{
    pub(super) async fn handle_commit(
        &mut self,
        final_payload: B::Final,
        mut reply: oneshot::Sender<Result<B::SegmentOutput, DraftCommitError<B::Error>>>,
    ) -> bool {
        if self.preview_state.accepted_without_id() {
            let _ = reply.send(Err(DraftCommitError::AcceptedWithoutId));
            return true;
        }
        self.source.begin_transition();
        self.flush_waiters.drain(..).for_each(|waiter| {
            let _ = waiter.reply.send(Err(DraftFlushError::WorkerStopped));
        });
        let key = match self.backend.as_ref() {
            Some(backend) => backend.rate_limit_key(),
            None => {
                let _ = reply.send(Err(DraftCommitError::WorkerStoppedAfterCommand {
                    delivery: DeliveryCertainty::NotAttempted,
                }));
                return false;
            }
        };
        let mut payload_invalid = false;
        // Retry-history disposition only: the final outcome carries its
        // own disposition in the variant (#263). This remembers the last
        // classified failure across retries for the permit-wait deadline
        // delivery computation and the finish FinalError event.
        let mut last_failure_disposition: Option<DrafterErrorDisposition> = None;
        let operation_deadline =
            checked_timer_deadline(Instant::now(), self.config.terminal_timeout);
        let mut retry_not_before = None;
        let mut retry_count = 0;
        let request_class = self
            .backend
            .as_ref()
            .expect("backend exists for commit")
            .first_request_class(DrafterOperation::SegmentCommit);
        let result = loop {
            let (permit, operation_deadline) = match wait_for_terminal_permit(
                &self.limiter,
                key,
                DrafterPriority::SegmentCommit,
                request_class,
                &mut reply,
                operation_deadline,
                retry_not_before,
            )
            .await
            {
                TerminalWait::Permit(permit, deadline) => (permit, deadline),
                TerminalWait::AcquireError(error) => {
                    break TerminalOutcome::RateLimiter(error);
                }
                TerminalWait::Deadline => {
                    let delivery = last_failure_disposition
                        .map_or(DeliveryCertainty::NotAttempted, |d| d.delivery);
                    let disposition =
                        DrafterErrorDisposition { class: DrafterErrorClass::Ambiguous, delivery };
                    self.record_error(
                        DrafterEventKind::OperationDeadlineExceeded,
                        None,
                        Some(DrafterOperation::SegmentCommit),
                        disposition,
                    );
                    break TerminalOutcome::Synthetic {
                        failure: TerminalFailure::Deadline(disposition.delivery),
                        disposition,
                    };
                }
                TerminalWait::Cancelled => {
                    self.record(
                        DrafterEventKind::CallerCancelled,
                        None,
                        Some(DrafterOperation::SegmentCommit),
                    );
                    return false;
                }
            };
            let request_scheduling =
                request_scheduler_enabled(&self.limiter, self.backend.as_ref());
            let (mut permit, request_context) = if request_scheduling {
                split_request_context(
                    &self.limiter,
                    permit,
                    key,
                    DrafterPriority::SegmentCommit,
                    self.config.request_timeout,
                )
            } else {
                (Some(permit), None)
            };
            if request_scheduling {
                self.backend
                    .as_mut()
                    .expect("backend exists for commit permit")
                    .set_request_context(
                        request_context
                            .map(|context| context.with_enclosing_deadline(operation_deadline)),
                    );
            }

            let attempt = {
                let backend = self.backend.as_mut().expect("backend exists for commit");
                await_terminal_call(
                    backend.commit_segment_outcome(&final_payload),
                    (!request_scheduling).then_some(self.config.request_timeout),
                    operation_deadline,
                    &mut reply,
                )
                .await
            };
            match attempt {
                TerminalCall::Completed(Ok(DrafterTerminalOutcome::Acknowledged(output))) => {
                    complete_optional_permit(
                        &self.limiter,
                        &mut permit,
                        DrafterPermitCompletion::Success,
                    )
                    .await;
                    self.run_success_cleanup(key).await;
                    break TerminalOutcome::Success(output);
                }
                TerminalCall::Completed(Ok(DrafterTerminalOutcome::AcceptedWithoutId)) => {
                    complete_optional_permit(
                        &self.limiter,
                        &mut permit,
                        DrafterPermitCompletion::NoRequest,
                    )
                    .await;
                    break TerminalOutcome::AcceptedWithoutId;
                }
                TerminalCall::Completed(Err(error)) => {
                    if self
                        .backend
                        .as_ref()
                        .expect("backend exists after commit")
                        .is_request_timeout(&error)
                    {
                        complete_optional_permit(
                            &self.limiter,
                            &mut permit,
                            DrafterPermitCompletion::Failed,
                        )
                        .await;
                        let disposition = DrafterErrorDisposition {
                            class: DrafterErrorClass::Ambiguous,
                            delivery: DeliveryCertainty::Unknown,
                        };
                        self.record_error(
                            DrafterEventKind::BackendTimeout,
                            None,
                            Some(DrafterOperation::SegmentCommit),
                            disposition,
                        );
                        break TerminalOutcome::Synthetic {
                            failure: TerminalFailure::RequestTimeout,
                            disposition,
                        };
                    }
                    let disposition = self
                        .backend
                        .as_ref()
                        .expect("backend exists after commit")
                        .classify_error(DrafterOperation::SegmentCommit, &error);
                    let completion = match disposition.class {
                        DrafterErrorClass::RetryAfter { delay, scope } => {
                            DrafterPermitCompletion::RetryAfter { scope, duration: delay }
                        }
                        _ => DrafterPermitCompletion::Failed,
                    };
                    complete_optional_permit(&self.limiter, &mut permit, completion).await;
                    last_failure_disposition = Some(disposition);
                    if let DrafterErrorClass::RetryAfter { delay, scope: _scope } =
                        disposition.class
                    {
                        self.record(
                            DrafterEventKind::RetryAfter,
                            None,
                            Some(DrafterOperation::SegmentCommit),
                        );
                        if retry_count >= self.config.terminal_retry_budget {
                            self.record(
                                DrafterEventKind::RetryExhausted,
                                None,
                                Some(DrafterOperation::SegmentCommit),
                            );
                            break TerminalOutcome::Backend { error, disposition };
                        }
                        retry_count += 1;
                        // The overall deadline wins ties in the permit wait. A
                        // delay beyond it must time out, not panic or retry early.
                        retry_not_before = Some(
                            checked_timer_deadline(Instant::now(), delay)
                                .map_or(operation_deadline, |retry| retry.min(operation_deadline)),
                        );
                        continue;
                    }
                    payload_invalid =
                        matches!(disposition.class, DrafterErrorClass::InvalidPayload);
                    break TerminalOutcome::Backend { error, disposition };
                }
                TerminalCall::RequestTimeout => {
                    complete_optional_permit(
                        &self.limiter,
                        &mut permit,
                        DrafterPermitCompletion::Failed,
                    )
                    .await;
                    let disposition = DrafterErrorDisposition {
                        class: DrafterErrorClass::Ambiguous,
                        delivery: DeliveryCertainty::Unknown,
                    };
                    self.record_error(
                        DrafterEventKind::BackendTimeout,
                        None,
                        Some(DrafterOperation::SegmentCommit),
                        disposition,
                    );
                    break TerminalOutcome::Synthetic {
                        failure: TerminalFailure::RequestTimeout,
                        disposition,
                    };
                }
                TerminalCall::Deadline => {
                    complete_optional_permit(
                        &self.limiter,
                        &mut permit,
                        DrafterPermitCompletion::Failed,
                    )
                    .await;
                    let disposition = DrafterErrorDisposition {
                        class: DrafterErrorClass::Ambiguous,
                        delivery: DeliveryCertainty::Unknown,
                    };
                    self.record_error(
                        DrafterEventKind::OperationDeadlineExceeded,
                        None,
                        Some(DrafterOperation::SegmentCommit),
                        disposition,
                    );
                    break TerminalOutcome::Synthetic {
                        failure: TerminalFailure::Deadline(DeliveryCertainty::Unknown),
                        disposition,
                    };
                }
                TerminalCall::Cancelled => {
                    self.record(
                        DrafterEventKind::CallerCancelled,
                        None,
                        Some(DrafterOperation::SegmentCommit),
                    );
                    return false;
                }
            }
        };
        let cleanup_delivery = terminal_delivery_certainty(&result);
        let should_cleanup = matches!(
            cleanup_delivery,
            Some(DeliveryCertainty::NotAttempted | DeliveryCertainty::Rejected)
        ) && !payload_invalid;
        let (failed_delivery_cleanup, cleanup_timed_out) = if should_cleanup {
            let request_scheduling =
                request_scheduler_enabled(&self.limiter, self.backend.as_ref())
                    && self.backend.as_ref().is_some_and(DrafterBackend::abort_request_possible);
            if !request_scheduling {
                self.backend
                    .as_mut()
                    .expect("backend exists for cleanup")
                    .set_request_context(None);
            }
            if let Some(cleanup_deadline) =
                checked_timer_deadline(Instant::now(), self.config.request_timeout)
            {
                if request_scheduling {
                    match tokio::time::timeout_at(
                        cleanup_deadline,
                        acquire_request_context(
                            &self.limiter,
                            key,
                            DrafterPriority::ChangedPreview,
                            self.cleanup_request_class(),
                            self.config.request_timeout,
                        ),
                    )
                    .await
                    {
                        Ok(Ok(context)) => {
                            let backend =
                                self.backend.as_mut().expect("backend exists for cleanup");
                            backend.set_request_context(Some(
                                context.with_enclosing_deadline(cleanup_deadline),
                            ));
                            match tokio::time::timeout_at(cleanup_deadline, backend.abort()).await {
                                Ok(Ok(())) => (None, false),
                                Ok(Err(error)) => (
                                    Some((
                                        backend.classify_error(DrafterOperation::Cleanup, &error),
                                        backend.preview_message_id(),
                                    )),
                                    false,
                                ),
                                Err(_) => (None, true),
                            }
                        }
                        Ok(Err(_)) | Err(_) => (None, true),
                    }
                } else {
                    let backend = self.backend.as_mut().expect("backend exists for cleanup");
                    match tokio::time::timeout_at(cleanup_deadline, backend.abort()).await {
                        Ok(Ok(())) => (None, false),
                        Ok(Err(error)) => (
                            Some((
                                backend.classify_error(DrafterOperation::Cleanup, &error),
                                backend.preview_message_id(),
                            )),
                            false,
                        ),
                        Err(_) => (None, true),
                    }
                }
            } else {
                (None, true)
            }
        } else {
            (None, false)
        };
        if cleanup_timed_out {
            self.record_error(
                DrafterEventKind::BackendTimeout,
                None,
                Some(DrafterOperation::Cleanup),
                DrafterErrorDisposition {
                    class: DrafterErrorClass::Ambiguous,
                    delivery: DeliveryCertainty::Unknown,
                },
            );
        }
        let cleanup_failure =
            self.backend.as_mut().expect("backend exists after commit").take_cleanup_failure();
        if let Some((disposition, preview_message_id)) = failed_delivery_cleanup {
            self.observe_cleanup_disposition(disposition, preview_message_id);
        }
        if let Some(failure) = cleanup_failure {
            self.observe_cleanup_failure(failure);
        }
        match result {
            TerminalOutcome::Success(output) => {
                self.record(
                    DrafterEventKind::SegmentCommit,
                    None,
                    Some(DrafterOperation::SegmentCommit),
                );
                self.reset_segment_state();
                self.segment = self.segment.saturating_add(1);
                self.segment_counter.store(self.segment, Ordering::Release);
                self.record(DrafterEventKind::SegmentRotate, None, None);
                self.source.reopen_segment();
                self.sync_generation();
                let _ = reply.send(Ok(output));
                true
            }
            TerminalOutcome::AcceptedWithoutId => {
                self.source.close();
                let _ = reply.send(Err(DraftCommitError::AcceptedWithoutId));
                false
            }
            TerminalOutcome::RateLimiter(error) => {
                self.record(
                    DrafterEventKind::SegmentCommitError,
                    None,
                    Some(DrafterOperation::SegmentCommit),
                );
                self.source.close();
                let _ = reply.send(Err(DraftCommitError::RateLimiter(error)));
                false
            }
            TerminalOutcome::Backend { error, disposition } => {
                self.record_error(
                    DrafterEventKind::SegmentCommitError,
                    None,
                    Some(DrafterOperation::SegmentCommit),
                    disposition,
                );
                if !payload_invalid {
                    self.source.close();
                }
                let _ = reply.send(Err(DraftCommitError::Backend {
                    source: error,
                    class: disposition.class,
                    delivery: disposition.delivery,
                }));
                payload_invalid
            }
            TerminalOutcome::Synthetic { failure, disposition } => {
                self.record_error(
                    DrafterEventKind::SegmentCommitError,
                    None,
                    Some(DrafterOperation::SegmentCommit),
                    disposition,
                );
                self.source.close();
                let error = match failure {
                    TerminalFailure::RequestTimeout => {
                        DraftCommitError::RequestTimeout { delivery: DeliveryCertainty::Unknown }
                    }
                    TerminalFailure::Deadline(delivery) => {
                        DraftCommitError::DeadlineExceeded { delivery }
                    }
                };
                let _ = reply.send(Err(error));
                false
            }
        }
    }

    pub(super) async fn handle_finish(
        &mut self,
        final_payload: B::Final,
        mut reply: oneshot::Sender<Result<B::Output, DraftFinishError<B::Error>>>,
    ) -> bool {
        self.record(DrafterEventKind::FinishStart, None, Some(DrafterOperation::Final));
        self.source.close();
        self.flush_waiters.drain(..).for_each(|waiter| {
            let _ = waiter.reply.send(Err(DraftFlushError::WorkerStopped));
        });
        if self.preview_state.accepted_without_id() {
            self.backend.take();
            let _ = reply.send(Err(DraftFinishError::AcceptedWithoutId));
            return false;
        }
        let key = match self.backend.as_ref() {
            Some(backend) => backend.rate_limit_key(),
            None => {
                let _ = reply.send(Err(DraftFinishError::WorkerStoppedAfterCommand {
                    delivery: DeliveryCertainty::NotAttempted,
                }));
                return false;
            }
        };
        // Retry-history disposition only: the final outcome carries its
        // own disposition in the variant (#263). This remembers the last
        // classified failure across retries for the permit-wait deadline
        // delivery computation and the finish FinalError event.
        let mut last_failure_disposition: Option<DrafterErrorDisposition> = None;
        let operation_deadline =
            checked_timer_deadline(Instant::now(), self.config.terminal_timeout);
        let mut retry_not_before = None;
        let mut retry_count = 0;
        let request_class = self
            .backend
            .as_ref()
            .expect("backend exists for finish")
            .first_request_class(DrafterOperation::Final);
        let result = loop {
            let (permit, operation_deadline) = match wait_for_terminal_permit(
                &self.limiter,
                key,
                DrafterPriority::Final,
                request_class,
                &mut reply,
                operation_deadline,
                retry_not_before,
            )
            .await
            {
                TerminalWait::Permit(permit, deadline) => (permit, deadline),
                TerminalWait::AcquireError(error) => {
                    break TerminalOutcome::RateLimiter(error);
                }
                TerminalWait::Deadline => {
                    let delivery = last_failure_disposition
                        .map_or(DeliveryCertainty::NotAttempted, |d| d.delivery);
                    let disposition =
                        DrafterErrorDisposition { class: DrafterErrorClass::Ambiguous, delivery };
                    self.record_error(
                        DrafterEventKind::OperationDeadlineExceeded,
                        None,
                        Some(DrafterOperation::Final),
                        disposition,
                    );
                    break TerminalOutcome::Synthetic {
                        failure: TerminalFailure::Deadline(disposition.delivery),
                        disposition,
                    };
                }
                TerminalWait::Cancelled => {
                    self.record(
                        DrafterEventKind::CallerCancelled,
                        None,
                        Some(DrafterOperation::Final),
                    );
                    return false;
                }
            };
            let request_scheduling =
                request_scheduler_enabled(&self.limiter, self.backend.as_ref());
            let (mut permit, request_context) = if request_scheduling {
                split_request_context(
                    &self.limiter,
                    permit,
                    key,
                    DrafterPriority::Final,
                    self.config.request_timeout,
                )
            } else {
                (Some(permit), None)
            };
            if request_scheduling {
                self.backend
                    .as_mut()
                    .expect("backend exists for finish permit")
                    .set_request_context(
                        request_context
                            .map(|context| context.with_enclosing_deadline(operation_deadline)),
                    );
            }

            let attempt = {
                let backend = self.backend.as_mut().expect("backend exists for finish");
                await_terminal_call(
                    backend.finish_outcome(&final_payload),
                    (!request_scheduling).then_some(self.config.request_timeout),
                    operation_deadline,
                    &mut reply,
                )
                .await
            };
            match attempt {
                TerminalCall::Completed(Ok(DrafterTerminalOutcome::Acknowledged(output))) => {
                    complete_optional_permit(
                        &self.limiter,
                        &mut permit,
                        DrafterPermitCompletion::Success,
                    )
                    .await;
                    self.run_success_cleanup(key).await;
                    break TerminalOutcome::Success(output);
                }
                TerminalCall::Completed(Ok(DrafterTerminalOutcome::AcceptedWithoutId)) => {
                    complete_optional_permit(
                        &self.limiter,
                        &mut permit,
                        DrafterPermitCompletion::NoRequest,
                    )
                    .await;
                    break TerminalOutcome::AcceptedWithoutId;
                }
                TerminalCall::Completed(Err(error)) => {
                    if self
                        .backend
                        .as_ref()
                        .expect("backend exists after finish")
                        .is_request_timeout(&error)
                    {
                        complete_optional_permit(
                            &self.limiter,
                            &mut permit,
                            DrafterPermitCompletion::Failed,
                        )
                        .await;
                        let disposition = DrafterErrorDisposition {
                            class: DrafterErrorClass::Ambiguous,
                            delivery: DeliveryCertainty::Unknown,
                        };
                        self.record_error(
                            DrafterEventKind::BackendTimeout,
                            None,
                            Some(DrafterOperation::Final),
                            disposition,
                        );
                        break TerminalOutcome::Synthetic {
                            failure: TerminalFailure::RequestTimeout,
                            disposition,
                        };
                    }
                    let disposition = self
                        .backend
                        .as_ref()
                        .expect("backend exists after finish")
                        .classify_error(DrafterOperation::Final, &error);
                    let completion = match disposition.class {
                        DrafterErrorClass::RetryAfter { delay, scope } => {
                            DrafterPermitCompletion::RetryAfter { scope, duration: delay }
                        }
                        _ => DrafterPermitCompletion::Failed,
                    };
                    complete_optional_permit(&self.limiter, &mut permit, completion).await;
                    last_failure_disposition = Some(disposition);
                    if let DrafterErrorClass::RetryAfter { delay, scope: _scope } =
                        disposition.class
                    {
                        self.record(
                            DrafterEventKind::RetryAfter,
                            None,
                            Some(DrafterOperation::Final),
                        );
                        if retry_count >= self.config.terminal_retry_budget {
                            self.record(
                                DrafterEventKind::RetryExhausted,
                                None,
                                Some(DrafterOperation::Final),
                            );
                            break TerminalOutcome::Backend { error, disposition };
                        }
                        retry_count += 1;
                        // The overall deadline wins ties in the permit wait. A
                        // delay beyond it must time out, not panic or retry early.
                        retry_not_before = Some(
                            checked_timer_deadline(Instant::now(), delay)
                                .map_or(operation_deadline, |retry| retry.min(operation_deadline)),
                        );
                        continue;
                    }
                    break TerminalOutcome::Backend { error, disposition };
                }
                TerminalCall::RequestTimeout => {
                    complete_optional_permit(
                        &self.limiter,
                        &mut permit,
                        DrafterPermitCompletion::Failed,
                    )
                    .await;
                    let disposition = DrafterErrorDisposition {
                        class: DrafterErrorClass::Ambiguous,
                        delivery: DeliveryCertainty::Unknown,
                    };
                    self.record_error(
                        DrafterEventKind::BackendTimeout,
                        None,
                        Some(DrafterOperation::Final),
                        disposition,
                    );
                    break TerminalOutcome::Synthetic {
                        failure: TerminalFailure::RequestTimeout,
                        disposition,
                    };
                }
                TerminalCall::Deadline => {
                    complete_optional_permit(
                        &self.limiter,
                        &mut permit,
                        DrafterPermitCompletion::Failed,
                    )
                    .await;
                    let disposition = DrafterErrorDisposition {
                        class: DrafterErrorClass::Ambiguous,
                        delivery: DeliveryCertainty::Unknown,
                    };
                    self.record_error(
                        DrafterEventKind::OperationDeadlineExceeded,
                        None,
                        Some(DrafterOperation::Final),
                        disposition,
                    );
                    break TerminalOutcome::Synthetic {
                        failure: TerminalFailure::Deadline(DeliveryCertainty::Unknown),
                        disposition,
                    };
                }
                TerminalCall::Cancelled => {
                    self.record(
                        DrafterEventKind::CallerCancelled,
                        None,
                        Some(DrafterOperation::Final),
                    );
                    return false;
                }
            }
        };
        let cleanup_delivery = terminal_delivery_certainty(&result);
        let (failed_delivery_cleanup, cleanup_timed_out) = if matches!(
            cleanup_delivery,
            Some(DeliveryCertainty::NotAttempted | DeliveryCertainty::Rejected)
        ) {
            let request_scheduling =
                request_scheduler_enabled(&self.limiter, self.backend.as_ref())
                    && self.backend.as_ref().is_some_and(DrafterBackend::abort_request_possible);
            if !request_scheduling {
                self.backend
                    .as_mut()
                    .expect("backend exists for cleanup")
                    .set_request_context(None);
            }
            if let Some(cleanup_deadline) =
                checked_timer_deadline(Instant::now(), self.config.request_timeout)
            {
                if request_scheduling {
                    match tokio::time::timeout_at(
                        cleanup_deadline,
                        acquire_request_context(
                            &self.limiter,
                            key,
                            DrafterPriority::ChangedPreview,
                            self.cleanup_request_class(),
                            self.config.request_timeout,
                        ),
                    )
                    .await
                    {
                        Ok(Ok(context)) => {
                            let backend =
                                self.backend.as_mut().expect("backend exists for cleanup");
                            backend.set_request_context(Some(
                                context.with_enclosing_deadline(cleanup_deadline),
                            ));
                            match tokio::time::timeout_at(cleanup_deadline, backend.abort()).await {
                                Ok(Ok(())) => (None, false),
                                Ok(Err(error)) => (
                                    Some((
                                        backend.classify_error(DrafterOperation::Cleanup, &error),
                                        backend.preview_message_id(),
                                    )),
                                    false,
                                ),
                                Err(_) => (None, true),
                            }
                        }
                        Ok(Err(_)) | Err(_) => (None, true),
                    }
                } else {
                    let backend = self.backend.as_mut().expect("backend exists for cleanup");
                    match tokio::time::timeout_at(cleanup_deadline, backend.abort()).await {
                        Ok(Ok(())) => (None, false),
                        Ok(Err(error)) => (
                            Some((
                                backend.classify_error(DrafterOperation::Cleanup, &error),
                                backend.preview_message_id(),
                            )),
                            false,
                        ),
                        Err(_) => (None, true),
                    }
                }
            } else {
                (None, true)
            }
        } else {
            (None, false)
        };
        if cleanup_timed_out {
            self.record_error(
                DrafterEventKind::BackendTimeout,
                None,
                Some(DrafterOperation::Cleanup),
                DrafterErrorDisposition {
                    class: DrafterErrorClass::Ambiguous,
                    delivery: DeliveryCertainty::Unknown,
                },
            );
        }
        let cleanup_failure =
            self.backend.as_mut().expect("backend exists after cleanup").take_cleanup_failure();
        if let Some((disposition, preview_message_id)) = failed_delivery_cleanup {
            self.observe_cleanup_disposition(disposition, preview_message_id);
        }
        if let Some(failure) = cleanup_failure {
            self.observe_cleanup_failure(failure);
        }
        if matches!(&result, TerminalOutcome::Success(_)) {
            self.record(DrafterEventKind::FinalSuccess, None, Some(DrafterOperation::Final));
        } else if let Some(disposition) = result.disposition().or(last_failure_disposition) {
            self.record_error(
                DrafterEventKind::FinalError,
                None,
                Some(DrafterOperation::Final),
                disposition,
            );
        } else {
            self.record(DrafterEventKind::FinalError, None, Some(DrafterOperation::Final));
        }
        self.backend.take();
        let result = match result {
            TerminalOutcome::Success(output) => Ok(output),
            TerminalOutcome::AcceptedWithoutId => Err(DraftFinishError::AcceptedWithoutId),
            TerminalOutcome::RateLimiter(error) => Err(DraftFinishError::RateLimiter(error)),
            TerminalOutcome::Backend { error: source, disposition } => {
                Err(DraftFinishError::Backend {
                    source,
                    class: disposition.class,
                    delivery: disposition.delivery,
                })
            }
            TerminalOutcome::Synthetic { failure: TerminalFailure::RequestTimeout, .. } => {
                Err(DraftFinishError::RequestTimeout { delivery: DeliveryCertainty::Unknown })
            }
            TerminalOutcome::Synthetic { failure: TerminalFailure::Deadline(delivery), .. } => {
                Err(DraftFinishError::DeadlineExceeded { delivery })
            }
        };
        let _ = reply.send(result);
        false
    }

    pub(super) async fn handle_abort(
        &mut self,
        reply: oneshot::Sender<Result<(), DraftAbortError<B::Error>>>,
    ) -> bool {
        self.record(DrafterEventKind::Abort, None, Some(DrafterOperation::Cleanup));
        self.source.close();
        self.flush_waiters.drain(..).for_each(|waiter| {
            let _ = waiter.reply.send(Err(DraftFlushError::WorkerStopped));
        });
        if self.preview_state.accepted_without_id() {
            self.backend.take();
            let _ = reply.send(Ok(()));
            return false;
        }
        if self.backend.is_none() {
            let _ = reply.send(Err(DraftAbortError::WorkerStopped));
            return false;
        }
        let request_scheduling = request_scheduler_enabled(&self.limiter, self.backend.as_ref())
            && self.backend.as_ref().is_some_and(DrafterBackend::abort_request_possible);
        if !request_scheduling {
            self.backend.as_mut().expect("backend exists for abort").set_request_context(None);
        }
        let cleanup_deadline = checked_timer_deadline(Instant::now(), self.config.request_timeout);
        let timed_result = if let Some(cleanup_deadline) = cleanup_deadline {
            if request_scheduling {
                let key = self.backend.as_ref().expect("backend exists for abort").rate_limit_key();
                match tokio::time::timeout_at(
                    cleanup_deadline,
                    acquire_request_context(
                        &self.limiter,
                        key,
                        DrafterPriority::ChangedPreview,
                        self.cleanup_request_class(),
                        self.config.request_timeout,
                    ),
                )
                .await
                {
                    Ok(Ok(context)) => {
                        let backend = self.backend.as_mut().expect("backend exists for abort");
                        backend.set_request_context(Some(
                            context.with_enclosing_deadline(cleanup_deadline),
                        ));
                        Some(tokio::time::timeout_at(cleanup_deadline, backend.abort()).await)
                    }
                    Ok(Err(error)) => {
                        let _ = reply.send(Err(DraftAbortError::RateLimiter(error)));
                        self.backend.take();
                        return false;
                    }
                    Err(_) => {
                        self.record_error(
                            DrafterEventKind::BackendTimeout,
                            None,
                            Some(DrafterOperation::Cleanup),
                            DrafterErrorDisposition {
                                class: DrafterErrorClass::Ambiguous,
                                delivery: DeliveryCertainty::Unknown,
                            },
                        );
                        let _ = reply.send(Err(DraftAbortError::RequestTimeout));
                        self.backend.take();
                        return false;
                    }
                }
            } else {
                let backend = self.backend.as_mut().expect("backend exists for abort");
                Some(tokio::time::timeout_at(cleanup_deadline, backend.abort()).await)
            }
        } else {
            None
        };
        let result = match timed_result {
            Some(Ok(result)) => result,
            Some(Err(_)) | None => {
                self.record_error(
                    DrafterEventKind::BackendTimeout,
                    None,
                    Some(DrafterOperation::Cleanup),
                    DrafterErrorDisposition {
                        class: DrafterErrorClass::Ambiguous,
                        delivery: DeliveryCertainty::Unknown,
                    },
                );
                let _ = reply.send(Err(DraftAbortError::RequestTimeout));
                self.backend.take();
                return false;
            }
        };
        let error_disposition = result.as_ref().err().map(|error| {
            self.backend
                .as_ref()
                .expect("backend exists after abort")
                .classify_error(DrafterOperation::Cleanup, error)
        });
        if let Some(
            disposition @ DrafterErrorDisposition {
                class: DrafterErrorClass::RetryAfter { delay, scope },
                ..
            },
        ) = error_disposition
        {
            self.record_error(
                DrafterEventKind::RetryAfter,
                None,
                Some(DrafterOperation::Cleanup),
                disposition,
            );
            if !self.limiter.completion_handles_retry_after() {
                self.limiter.penalize(scope, delay);
            }
        }
        if result.is_err() {
            if let Some(disposition) = error_disposition {
                self.record_error(
                    DrafterEventKind::CleanupError,
                    None,
                    Some(DrafterOperation::Cleanup),
                    disposition,
                );
                self.record_error(
                    DrafterEventKind::AbortError,
                    None,
                    Some(DrafterOperation::Cleanup),
                    disposition,
                );
            }
        }
        self.backend.take();
        let _ = reply.send(result.map_err(DraftAbortError::Backend));
        false
    }
}
