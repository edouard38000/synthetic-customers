//! Generators for the data file properties: saved answers (scored or not) as a run writes them,
//! with text a Synthetic customer could answer (quotes, newlines, accents, emoji, control
//! characters), and where an interruption cuts the last line.

use std::ops::ControlFlow;

use ephyra::Source;
use indexmap::IndexMap;
use synthetic_customers::run::{SavedAnswer, Score};
use synthetic_customers::ssr::{expected_rating, similarities_to_distribution};

use super::ssr::{epsilon, similarities};

/// A piece of text, from pieces an answer or a name may hold.
fn text(g: &mut Source, max_parts: usize) -> String {
    const PARTS: &[&str] = &[
        "I'd buy it",
        "No",
        " ",
        "\"",
        "\\",
        "\n",
        "\r\n",
        "\t",
        "\u{0}",
        "\u{1f}",
        "é",
        "’",
        "€",
        "日本",
        "🛒",
        "👩‍👩‍👧",
        "\u{2028}",
        "\u{feff}",
        "{",
        "}",
        "null",
        "maybe, at $5",
    ];
    (0..g.int(0..=max_parts))
        .map(|_| *g.pick(PARTS))
        .collect::<String>()
}

fn score(g: &mut Source) -> Option<Score> {
    if g.bool_with(0.3) {
        return None;
    }
    let distribution = similarities_to_distribution(&similarities(g), epsilon(g));
    Some(Score {
        expected_rating: expected_rating(&distribution),
        distribution,
    })
}

/// Saved answers of up to three Concepts, one line per customer (a run keeps one per customer
/// once it rewrites the file).
pub fn records(g: &mut Source) -> Vec<SavedAnswer> {
    let concepts: Vec<String> = (0..g.int(1..=3usize))
        .map(|i| format!("Concept {i}{}", text(g, 2)))
        .collect();
    let mut out = Vec::new();
    for concept in &concepts {
        for customer in 1..=g.int(0..=5usize) {
            let attributes: IndexMap<String, String> = (0..g.int(0..=3usize))
                .map(|a| (format!("a{a}{}", text(g, 1)), text(g, 3)))
                .collect();
            out.push(SavedAnswer {
                concept: concept.clone(),
                customer,
                attributes,
                answer: text(g, 12),
                score: score(g),
            });
        }
    }
    // Lines are written in the order answers arrive, not customer by customer.
    for i in (1..out.len()).rev() {
        out.swap(i, g.int(0..=i));
    }
    out
}

pub fn shrink_records(
    r: &[SavedAnswer],
    visit: &mut dyn FnMut(Vec<SavedAnswer>) -> ControlFlow<()>,
) -> ControlFlow<()> {
    for i in 0..r.len() {
        let mut fewer = r.to_vec();
        fewer.remove(i);
        visit(fewer)?;
    }
    for i in 0..r.len() {
        let one = &r[i];
        let mut candidates: Vec<SavedAnswer> = Vec::new();
        // "Concept N" with what followed it dropped: still unique per Concept.
        let plain: String = one.concept.chars().take("Concept 0".len()).collect();
        if plain != one.concept {
            candidates.push(SavedAnswer {
                concept: plain,
                ..one.clone()
            });
        }
        if !one.attributes.is_empty() {
            candidates.push(SavedAnswer {
                attributes: IndexMap::new(),
                ..one.clone()
            });
        }
        if one.score.is_some() {
            candidates.push(SavedAnswer {
                score: None,
                ..one.clone()
            });
        }
        let chars: Vec<char> = one.answer.chars().collect();
        if !chars.is_empty() {
            for answer in [
                String::new(),
                chars[..chars.len() / 2].iter().collect(),
                chars[chars.len() / 2..].iter().collect(),
                chars[1..].iter().collect(),
                chars[..chars.len() - 1].iter().collect(),
            ] {
                if answer.len() < one.answer.len() {
                    candidates.push(SavedAnswer {
                        answer,
                        ..one.clone()
                    });
                }
            }
        }
        for candidate in candidates {
            let mut smaller = r.to_vec();
            // Every line of a Concept takes the shorter name, so keys stay unique.
            if candidate.concept != one.concept {
                for other in smaller.iter_mut().filter(|o| o.concept == one.concept) {
                    other.concept = candidate.concept.clone();
                }
            }
            smaller[i] = candidate;
            visit(smaller)?;
        }
    }
    ControlFlow::Continue(())
}

/// Saved answers, at least one, and where in the last line the interruption cut it: a fraction
/// of its bytes, so the cut lands anywhere in it, inside a character's bytes too.
#[derive(Debug, Clone, PartialEq)]
pub struct Cut {
    pub records: Vec<SavedAnswer>,
    pub at: f64,
}

pub fn cut(g: &mut Source) -> Cut {
    let mut records = records(g);
    if records.is_empty() {
        records.push(SavedAnswer {
            concept: "Concept".into(),
            customer: 1,
            attributes: IndexMap::new(),
            answer: text(g, 12),
            score: score(g),
        });
    }
    Cut {
        records,
        at: g.f64(),
    }
}

pub fn shrink_cut(c: &Cut, visit: &mut dyn FnMut(Cut) -> ControlFlow<()>) -> ControlFlow<()> {
    shrink_records(&c.records, &mut |records| {
        if records.is_empty() {
            ControlFlow::Continue(())
        } else {
            visit(Cut { records, at: c.at })
        }
    })
}
