-- Reference model for profiles.pl and the finite part of runner.pl.
-- Run with lean --run to emit an oracle for the production predicates.
import Std

inductive Profile where
  | code | readonly | build | plan | review
  deriving Repr, DecidableEq

inductive Operation where
  | read | write | shell | external | memory
  deriving Repr, DecidableEq

inductive Decision where
  | allow | ask | deny
  deriving Repr, DecidableEq

def writable : Profile → Bool
  | .code | .build => true
  | _ => false

def policy (p : Profile) : Operation → Decision
  | .read => .allow
  | _ => if writable p then .ask else .deny

def admitted (p : Profile) (op : Operation) (approved : Bool) : Bool :=
  match policy p op with
  | .deny => false
  | .allow => true
  | .ask => approved

theorem protectedEffects (p : Profile) (op : Operation) (consent : Bool)
    (effect : op ≠ .read) (runs : admitted p op consent = true) :
    writable p = true ∧ consent = true := by
  cases op <;> cases p <;> simp_all [admitted, policy, writable]

-- The state is the number of remaining batches. A refusal or a final
-- answer terminates immediately. A retry changes neither state nor count.
def advance : Nat → Option Nat
  | 0 => none
  | n + 1 => some n

inductive Trace : Nat → Nat → Prop where
  | stop (fuel) : Trace fuel 0
  | retry {fuel n} : Trace fuel n → Trace fuel n
  | batch {fuel left n} : advance fuel = some left → Trace left n → Trace fuel (n + 1)

theorem bounded {fuel n} (run : Trace fuel n) : n ≤ fuel := by
  induction run with
  | stop => exact Nat.zero_le _
  | retry _ ih => exact ih
  | @batch fuel left n step _ ih =>
    cases fuel with
    | zero => contradiction
    | succ k =>
      simp [advance] at step
      exact Nat.succ_le_succ (step.symm ▸ ih)

theorem finalCannotDispatch {n} (run : Trace 0 n) : n = 0 :=
  Nat.eq_zero_of_le_zero (bounded run)

-- A cancellation is sticky within a turn. Model a batch by polling before
-- each call. The list returned is precisely the calls started, in order.
inductive Action where
  | cancel
  | request (id : Nat)
  | retry

def starts : Bool → List Action → List Nat
  | _, [] => []
  | _, .cancel :: rest => starts true rest
  | stopped, .retry :: rest => starts stopped rest
  | true, .request _ :: rest => starts true rest
  | false, .request id :: rest => id :: starts false rest

theorem stoppedStartsNothing (rest : List Action) : starts true rest = [] := by
  induction rest with
  | nil => rfl
  | cons action _ ih => cases action <;> exact ih

theorem cancelPreservesPrefix (before after : List Action) :
    starts false (before ++ .cancel :: after) = starts false before := by
  induction before with
  | nil => exact stoppedStartsNothing after
  | cons action rest ih =>
    cases action <;> simp [starts, stoppedStartsNothing, ih]

-- Stable wire names independent of Lean's pretty-printer.
def name [Repr α] (a : α) : String := (reprStr a).splitOn "." |>.getLast!

def main : IO Unit := do
  for p in [Profile.code, .readonly, .build, .plan, .review] do
    for op in [Operation.read, .write, .shell, .external, .memory] do
      IO.println s!"{name p} {name op} {name (policy p op)}"
  for i in [0:64] do
    match advance (i+1) with
    | none => IO.println "invalid"
    | some 0 => IO.println "final"
    | some n => IO.println s!"more({n})"
  IO.println "more(unlimited)"
