import Spec.MultipartOccurrence
namespace multipart_occurrence_spec

def keep_attachment_name (hasCapacity seen : Bool) : Bool :=
  Teloxide.MultipartOccurrence.keeps hasCapacity seen

end multipart_occurrence_spec
