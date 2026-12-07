namespace parse_mode_policy_spec

def should_apply_default (has_entities has_mode : Bool) : Bool :=
  match has_entities, has_mode with
  | false, false => true
  | _, _ => false

end parse_mode_policy_spec
