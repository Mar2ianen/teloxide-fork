import Spec.StorageVersionAdmission
namespace storage_version_admission_spec

def admits (instanceMatches keyMatches provisional ownerMatches commitAcknowledged : Bool) : Bool :=
  Teloxide.StorageVersionAdmission.admits instanceMatches keyMatches provisional
    ownerMatches commitAcknowledged

end storage_version_admission_spec
