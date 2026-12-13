import Spec.DispatcherWorker
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

-- The generated model observes both outputs of the production mutable
-- transition: the retained ownership slot and the abort capability offered
-- to the Tokio effect adapter. No Tokio scheduler is modeled here.
unseal Result in
@[utf16_audit]
theorem model_dispatcher_worker_release.proof.refines :
    model_dispatcher_worker_release.obligation.refines := by
  intro owned joined
  cases owned <;> cases joined <;>
    simp [model_dispatcher_worker_release, dispatcher_worker_owner.release_worker,
      dispatcher_worker_spec.releaseWorker, Teloxide.DispatcherWorker.release,
      Bind.bind, Aeneas.Std.bind_ok]

end teloxide_utf16_verification
