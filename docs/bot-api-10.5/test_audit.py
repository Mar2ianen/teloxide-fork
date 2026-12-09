import copy
import unittest

from audit import check_coverage, object_field_drift, read_inputs, unique_by_name


class ObjectCoverageTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        parser, cls.schema, _ = read_inputs()
        cls.tables = parser.object_tables
        cls.known = object_field_drift(cls.tables, cls.schema)

    def test_checklist_omission_is_detected_from_official_html(self):
        required = {field: kind for field, kind, _ in self.tables["ChecklistTask"]}
        self.assertEqual(required["completed_by_chat"], "Chat")
        issue = "ChecklistTask.completed_by_chat: missing optional Chat field"
        if issue in self.known:
            with self.assertRaisesRegex(ValueError, r"new drift: ChecklistTask\.completed_by_chat"):
                check_coverage(self.tables, self.schema, self.known - {issue})
        else:
            self.reject_removed_checklist_field("completed_by_chat", "optional")

    def reject_removed_checklist_field(self, field, requiredness):
        mutant = copy.deepcopy(self.schema)
        tasks = unique_by_name(mutant["objects"], "schema object")["ChecklistTask"]
        props = tasks["properties"]
        tasks["properties"] = [prop for prop in props if prop["name"] != field]
        self.assertEqual(len(props) - len(tasks["properties"]), 1)
        with self.assertRaisesRegex(
            ValueError, rf"new drift: ChecklistTask\.{field}: missing {requiredness}"
        ):
            check_coverage(self.tables, mutant, self.known)

    def test_removed_required_field_fails_gate(self):
        self.reject_removed_checklist_field("text", "required")

    def test_removed_optional_field_fails_gate(self):
        self.reject_removed_checklist_field("text_entities", "optional")

    def test_false_requiredness_fails_gate(self):
        mutant = copy.deepcopy(self.schema)
        tasks = unique_by_name(mutant["objects"], "schema object")["ChecklistTask"]
        props = unique_by_name(tasks["properties"], "ChecklistTask property")
        props["text_entities"]["required"] = True
        with self.assertRaisesRegex(
            ValueError, r"new drift: ChecklistTask\.text_entities: requiredness"
        ):
            check_coverage(self.tables, mutant, self.known)

    def test_object_disappearing_fails_gate(self):
        mutant = copy.deepcopy(self.schema)
        mutant["objects"] = [obj for obj in mutant["objects"] if obj["name"] != "ChecklistTask"]
        with self.assertRaisesRegex(ValueError, "new drift: ChecklistTask: object field table"):
            check_coverage(self.tables, mutant, self.known)

    def test_array_element_type_change_fails_gate(self):
        mutant = copy.deepcopy(self.schema)
        tasks = unique_by_name(mutant["objects"], "schema object")["ChecklistTask"]
        props = unique_by_name(tasks["properties"], "ChecklistTask property")
        props["text_entities"]["type_info"]["array"]["reference"] = "User"
        with self.assertRaisesRegex(ValueError, r"new drift: ChecklistTask\.text_entities: type"):
            check_coverage(self.tables, mutant, self.known)


if __name__ == "__main__":
    unittest.main()
