import Spec.CommandRoute
import LeanRustGen.Obligation.teloxide_utf16_verification

open Aeneas Aeneas.Std Result

namespace teloxide_utf16_verification

unseal Result in
@[utf16_audit]
theorem model_command_route_step.proof.refines :
    model_command_route_step.obligation.refines := by
  intro legacy counted hit
  cases legacy with
  | none =>
    cases counted with
    | none => cases hit <;>
      simp [model_command_route_step, command_route_policy.command_route_step,
        command_route_spec.step, Teloxide.CommandRoute.advance, Teloxide.CommandRoute.select,
        Bind.bind, Aeneas.Std.bind_ok]
    | some seen =>
      cases seen <;> cases hit <;>
        simp [model_command_route_step, command_route_policy.command_route_step,
          command_route_spec.step, Teloxide.CommandRoute.advance, Teloxide.CommandRoute.select,
          Bind.bind, Aeneas.Std.bind_ok]
  | some known =>
    rcases known with ⟨errorFree, value⟩
    cases errorFree <;> cases hit <;>
      simp [model_command_route_step, command_route_policy.command_route_step,
        command_route_spec.step, Teloxide.CommandRoute.advance, Teloxide.CommandRoute.select,
        Bind.bind, Aeneas.Std.bind_ok]

end teloxide_utf16_verification
