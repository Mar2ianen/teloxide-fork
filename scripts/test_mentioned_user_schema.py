import importlib.util
from pathlib import Path
import unittest

SPEC = importlib.util.spec_from_file_location(
    "check_mentioned_user_schema", Path(__file__).with_name("check-mentioned-user-schema.py")
)
CHECKER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(CHECKER)


def reference(name):
    return {"kind": "reference", "name": name}


def fields(name, **types):
    return {
        "name": name,
        "data": {
            "kind": "fields",
            "fields": [{"name": field, "type": typ} for field, typ in types.items()],
        },
    }


class MentionedUserSchemaTests(unittest.TestCase):
    def setUp(self):
        self.base = [
            fields("Message", author=reference("User"), details=reference("Details")),
            fields("User"),
            fields("Details", again=reference("Details"), extra=reference("Empty")),
        ]
        self.unknown = {"name": "Empty", "data": {"kind": "unknown"}}

    def test_unresolved_in_otherwise_irrelevant_branch_rejected_even_if_allowlisted(self):
        with self.assertRaisesRegex(ValueError, "Details.extra: unresolved reference Empty"):
            CHECKER.edges({"objects": self.base}, {"Empty"})

    def test_unknown_in_otherwise_irrelevant_branch_requires_explicit_review(self):
        doc = {"objects": self.base + [self.unknown]}
        with self.assertRaisesRegex(ValueError, "Details.extra: unknown object shape Empty"):
            CHECKER.edges(doc)
        self.assertEqual(CHECKER.edges(doc, {"Empty"}), {"Message.author": reference("User")})

    def test_resolved_shape_is_traversed_even_if_previously_reviewed_as_empty(self):
        doc = {"objects": self.base + [fields("Empty", owner=reference("User"))]}
        graph = CHECKER.edges(doc, {"Empty"})
        self.assertEqual(graph["Empty.owner"], reference("User"))
        self.assertEqual(graph["Details.extra"], reference("Empty"))
        self.assertEqual(graph["Message.details"], reference("Details"))

    def test_unknown_unreachable_from_message_is_outside_scope(self):
        doc = {"objects": [fields("Message", author=reference("User")), fields("User"), self.unknown]}
        self.assertEqual(CHECKER.edges(doc), {"Message.author": reference("User")})
