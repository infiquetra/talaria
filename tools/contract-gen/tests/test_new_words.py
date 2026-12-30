"""Every word list that Hermes sends reads a word the contract does not have. What Talaria sends stays closed."""

from __future__ import annotations

import unittest
from unittest import mock

import contract_gen


def enum(name: str, *words: str) -> str:
    return (
        "#[derive(Clone, Copy)]\n"
        f"pub enum {name} {{\n" + "".join(f'    #[serde(rename = "{word.lower()}")]\n    {word},\n' for word in words) + "}\n"
        f"impl ::std::fmt::Display for {name} {{\n"
        "    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {\n"
        "        match *self {\n" + "".join(f'            Self::{word} => f.write_str("{word.lower()}"),\n' for word in words) + "        }\n    }\n}\n"
    )


SOURCE = (
    enum("Colour", "Red", "Blue")
    + enum("State", "On", "Off")
    + enum("Order", "Up", "Down")
    + enum("CatType", "Cat")
    + enum("DogType", "Dog")
    + """pub struct AskParams {
    #[serde(default = "defaults::ask_params_colour")]
    pub colour: Colour,
    pub order: Order,
}
pub struct AskResult {
    pub colour: Colour,
    pub state: ::std::option::Option<State>,
    pub pet: Pet,
}
pub struct Cat {
    pub type_: CatType,
}
pub struct Dog {
    pub type_: DogType,
}
#[serde(untagged)]
pub enum Pet {
    Cat(Cat),
    Dog(Dog),
}
pub mod defaults {
    pub(super) fn ask_params_colour() -> super::Colour {
        super::Colour::Red
    }
}
"""
)


def contract() -> dict:
    def ref(name: str) -> dict:
        return {"$ref": f"#/components/schemas/{name}"}

    def member(word: str) -> dict:
        return {"type": "object", "properties": {"type": {"const": word}}}

    pet = {"oneOf": [ref("Cat"), ref("Dog")], "discriminator": {"propertyName": "type", "mapping": {
        "cat": "#/components/schemas/Cat", "dog": "#/components/schemas/Dog"}}}
    return {
        "methods": [{"name": "ask", "params": [{"schema": ref("AskParams")}], "result": {"schema": ref("AskResult")}}],
        "x-canonical-methods": [],
        "x-notifications": [],
        "x-server-requests": [],
        "components": {"schemas": {"Cat": member("cat"), "Dog": member("dog"), "AskParams": {},
                                   "AskResult": {"properties": {"pet": pet}}}},
    }


class NewWordTests(unittest.TestCase):
    def setUp(self) -> None:
        sites = mock.patch.object(contract_gen, "KNOWN_DISCRIMINATORS", {"AskResult.pet"})
        sites.start()
        self.addCleanup(sites.stop)
        self.source, self.twice = contract_gen.read_new_words(SOURCE, contract())
        self.items = {(owner, defines): text for owner, defines, text in contract_gen.items_of(self.source)}

    def test_a_received_word_list_keeps_the_word_and_writes_it(self) -> None:
        self.assertIn("    #[serde(untagged)]\n    NotInContract(crate::word::Word),\n}", self.items["State", True])
        self.assertIn("Self::NotInContract(word) => ::std::fmt::Display::fmt(&word, f),", self.items["State", False])

    def test_a_list_that_talaria_only_sends_is_unchanged(self) -> None:
        self.assertIn(enum("Order", "Up", "Down"), self.source)

    def test_a_list_that_goes_both_ways_has_a_closed_form_for_sending(self) -> None:
        self.assertEqual(self.twice, {"Colour"})
        definition, _, display = enum("SentColour", "Red", "Blue").partition("impl")
        self.assertEqual(self.items["SentColour", True], definition)
        self.assertEqual(self.items["SentColour", False], "impl" + display)
        self.assertIn("NotInContract", self.items["Colour", True])
        self.assertIn("pub colour: SentColour,", self.items["AskParams", True])
        self.assertIn("pub colour: Colour,", self.items["AskResult", True])
        self.assertIn('"defaults::sent_ask_params_colour"', self.items["AskParams", True])
        self.assertIn("fn sent_ask_params_colour() -> super::SentColour {\n        super::SentColour::Red\n", self.source)

    def test_a_union_told_apart_by_a_word_keeps_the_whole_value(self) -> None:
        self.assertIn("    Dog(Dog),\n    NotInContract(::serde_json::Value),\n}", self.items["Pet", True])
        self.assertIn(enum("CatType", "Cat"), self.source)

    def test_a_word_with_the_name_of_the_new_variant_is_fatal(self) -> None:
        with self.assertRaisesRegex(contract_gen.ContractError, "rename the variant"):
            contract_gen.read_new_words(SOURCE.replace("    Off,", "    NotInContract,"), contract())

    def test_methods_send_the_closed_form(self) -> None:
        colour = {"schema": {"$ref": "#/components/schemas/Colour"}}
        entry = {"name": "paint", "params": [colour], "result": colour}
        call = contract_gen.render_methods([entry], {"Colour"})
        self.assertIn("type Params = crate::schemas::SentColour;", call)
        self.assertIn("type Result = crate::schemas::Colour;", call)
        question = contract_gen.render_methods([entry], {"Colour"}, server=True)
        self.assertIn("type Params = crate::schemas::Colour;", question)
        self.assertIn("type Result = crate::schemas::SentColour;", question)


if __name__ == "__main__":
    unittest.main()
