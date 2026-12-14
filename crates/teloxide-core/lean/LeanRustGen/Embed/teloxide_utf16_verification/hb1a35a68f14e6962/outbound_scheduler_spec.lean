import Aeneas
import Spec.OutboundScheduler
namespace outbound_scheduler_spec

open Aeneas Aeneas.Std

def shiftedSequence (sequence minimum : U64) : Option U64 :=
  if h : sequence.val - minimum.val < 2 ^ 64 then
    if minimum.val ≤ sequence.val then
      some (U64.ofNatCore (sequence.val - minimum.val) h)
    else none
  else none

def retireLane (pendingEmpty : Bool) (activePermits : Usize) : Bool :=
  Teloxide.OutboundScheduler.laneRetirable pendingEmpty activePermits.val

def retireWindow (remainingDebits : Usize) : Bool :=
  Teloxide.OutboundScheduler.windowRetirable remainingDebits.val

end outbound_scheduler_spec
