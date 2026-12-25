//! Generator for the report property: a run file as someone could type it, with pieces of
//! Markdown and HTML that could start a section, a quote or a tag of their own.

use ephyra::Source;
use indexmap::IndexMap;
use synthetic_customers::customer_mix::CustomerMix;
use synthetic_customers::run_file::{Concept, RunFile};

/// What someone typed in a run file: each Concept's name and text, and the ages of the
/// Customer mix.
#[derive(Debug, Clone, PartialEq)]
pub struct Typed {
    pub concepts: Vec<(String, String)>,
    pub ages: Vec<String>,
}

/// Never blank: a run file with an empty name or text is refused.
fn text(g: &mut Source) -> String {
    const PIECES: &[&str] = &[
        "Mint",
        "$4.99",
        " ",
        "\n",
        "\n\n",
        "\r\n",
        "\r",
        "# ",
        "## Who was asked",
        "---",
        "> ",
        "- ",
        "|",
        "`",
        "```",
        "**",
        "\\",
        "\"",
        "&",
        "<b>",
        "<!--",
        "<script>",
        "</blockquote>",
        "é",
        "🛒",
    ];
    let mut pieces = || -> String { (0..g.int(0..=6usize)).map(|_| *g.pick(PIECES)).collect() };
    format!("{}Mint{}", pieces(), pieces())
}

pub fn typed(g: &mut Source) -> Typed {
    Typed {
        concepts: (0..g.int(1..=3usize)).map(|_| (text(g), text(g))).collect(),
        // Numbered, because two ages of one Customer mix can't have the same name.
        ages: (0..g.int(1..=3usize))
            .map(|i| format!("{}{i}", text(g)))
            .collect(),
    }
}

impl Typed {
    /// The same run file in plain words.
    pub fn in_plain_words(&self) -> Self {
        Self {
            concepts: vec![("Mint".into(), "Mint".into()); self.concepts.len()],
            ages: (0..self.ages.len()).map(|i| format!("age {i}")).collect(),
        }
    }

    /// Each Concept's image is named after it.
    pub fn run_file(&self) -> RunFile {
        let mut run_file = RunFile::parse(
            "[[concepts]]\nname = \"A\"\ntext = \"A\"\n[customer_mix.age]\n\"18+\" = 1.0\n",
        )
        .unwrap();
        run_file.concepts = self
            .concepts
            .iter()
            .map(|(name, text)| Concept {
                name: name.clone(),
                text: text.clone(),
                image: Some(format!("{name}.png").into()),
            })
            .collect();
        let share = 1.0 / self.ages.len() as f64;
        let ages: IndexMap<String, f64> =
            self.ages.iter().map(|age| (age.clone(), share)).collect();
        run_file.customer_mix = CustomerMix::new([("age".to_string(), ages)].into()).unwrap();
        run_file
    }
}
