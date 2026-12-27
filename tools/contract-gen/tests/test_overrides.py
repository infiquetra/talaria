"""The archived_truncated field is added to TranscriptMessage, and no builders are generated."""

from __future__ import annotations

import unittest

import contract_gen

TYPIFY_SHAPE = """pub struct TranscriptMessage {
    pub role: ::std::string::String,
}
"""


class ArchivedTruncatedTests(unittest.TestCase):
    def test_the_struct_gains_the_field_once(self) -> None:
        text = contract_gen.postprocess_schemas_rs(TYPIFY_SHAPE)
        self.assertEqual(text.count("pub archived_truncated: ::std::option::Option<bool>,"), 1)
        self.assertEqual(text.count("crate::overrides::deserialize_archived_truncated"), 1)
        self.assertLess(text.index("pub archived_truncated"), text.index("pub role"))

    def test_output_without_the_struct_is_unchanged(self) -> None:
        self.assertEqual(contract_gen.postprocess_schemas_rs("// typify\n"), "// typify\n")

    def test_a_schema_that_declares_the_field_is_fatal(self) -> None:
        declared = TYPIFY_SHAPE.replace(
            "    pub role:", "    pub archived_truncated: ::std::option::Option<bool>,\n    pub role:", 1
        )
        with self.assertRaises(contract_gen.ContractError) as caught:
            contract_gen.postprocess_schemas_rs(declared)
        self.assertIn("remove the override", str(caught.exception))


class AdditionTests(unittest.TestCase):
    """Hermes sends the machine of an approval with a snapshot, but declares it only for the event."""

    def contract(self, **declared) -> dict:
        return {"components": {"schemas": {
            "CanonicalPendingPrompt": {"type": "object", "properties": {"why": {"type": "string"}, **declared}}}}}

    def test_the_snapshot_prompt_gains_the_machine(self) -> None:
        document = contract_gen.preprocess_schemas(self.contract())
        properties = document["$defs"]["CanonicalPendingPrompt"]["properties"]
        self.assertEqual(sorted(properties), ["boundary", "runs_on", "why"])
        self.assertIsNone(properties["runs_on"]["default"])

    def test_a_contract_that_declares_the_field_is_fatal(self) -> None:
        with self.assertRaises(contract_gen.ContractError) as caught:
            contract_gen.preprocess_schemas(self.contract(runs_on={"type": "string"}))
        self.assertIn("remove the addition", str(caught.exception))


class BuilderTests(unittest.TestCase):
    """Builders were three quarters of the generated source and nearly unused."""

    def test_typify_is_asked_to_leave_builders_out(self) -> None:
        self.assertIn("--no-builder", contract_gen.TYPIFY_ARGUMENTS)

    def test_output_with_builders_is_refused(self) -> None:
        with self.assertRaises(contract_gen.ContractError) as caught:
            contract_gen.postprocess_schemas_rs(TYPIFY_SHAPE + "pub mod builder {\n}\n")
        self.assertIn("--no-builder", str(caught.exception))

    def test_committed_schemas_have_no_builders(self) -> None:
        schemas = (contract_gen.OUT / "schemas.rs").read_text()
        self.assertFalse("mod builder" in schemas or "fn builder()" in schemas)


class ModelContractTests(unittest.TestCase):
    def test_mutation_result_keeps_unlisted_receipt_fields(self) -> None:
        contract = {"components": {"schemas": {
            "SessionMutateResult": {"type": "object", "properties": {
                "session_id": {"type": "string"},
            }},
            "OtherResult": {"type": "object"},
        }}}
        projected = contract_gen.preprocess_schemas(contract)["$defs"]
        self.assertEqual(projected["SessionMutateResult"]["additionalProperties"], {})
        self.assertNotIn("additionalProperties", projected["OtherResult"])
        self.assertNotIn("additionalProperties", contract["components"]["schemas"]["SessionMutateResult"])

    def test_normal_catalogue_omits_refresh_false_only_at_its_site(self) -> None:
        text = """pub struct ModelOptionsParams {
    #[serde(default)]
    pub include_unconfigured: bool,
    #[serde(default)]
    pub refresh: bool,
    #[serde(default)]
    pub picker_usage: bool,
}
pub struct OtherParams {
    #[serde(default)]
    pub refresh: bool,
}
"""
        result = contract_gen.postprocess_schemas_rs(text)
        expected = text.replace(
            "#[serde(default)]", '#[serde(default, skip_serializing_if = "::std::ops::Not::not")]', 3
        )
        self.assertEqual(result, expected)

    def test_changed_refresh_shape_requires_a_deliberate_override_update(self) -> None:
        with self.assertRaises(contract_gen.ContractError):
            contract_gen.postprocess_schemas_rs("pub struct ModelOptionsParams { pub refresh: Option<bool>, }")


if __name__ == "__main__":
    unittest.main()
