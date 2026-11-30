import Lean

initialize utf16AxiomAuditAttr : Lean.TagAttribute ←
  Lean.registerTagAttribute `utf16_audit
    "mark UTF-16 theorem declarations whose kernel axioms are audited"
