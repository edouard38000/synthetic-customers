//! Property tests with Ephyra (#20): rules that sampling Synthetic customers, SSR scoring, the
//! Spearman agreement, the report and the data file must always keep, checked on generated
//! inputs.
//!
//! The defaults below keep CI fast. A longer local run:
//! `EPHYRA_TESTS=20000 EPHYRA_BUDGET_MS=600000 cargo test --test props`.
//! A failure prints an `EPHYRA_REPLAY=seed:iteration` line that reruns exactly that case.
//!
//! A normal run replays and saves its counterexamples in the tracked `.ephyra/regressions/`.
//! A long run (the ignored `__ephyra_check_*` tests Ephyra adds, run with
//! `cargo test --test props -- --ignored`) keeps its own in `.ephyra/long-runs/`, which git
//! ignores and normal runs don't read: see [`props`]. `EPHYRA_REGRESSIONS_DIR` overrides both.
//! The setup follows cutroom-core's `tests/props.rs` (edouard38000/cutroom#72, #103).

use std::path::Path;

use ephyra::prelude::*;
use synthetic_customers::customer_mix::{CustomerMix, Rng, quota_counts};
use synthetic_customers::gold::{ranks, spearman};
use synthetic_customers::report::{Analysis, analyse, markdown};
use synthetic_customers::report_html::html;
use synthetic_customers::run::{SavedAnswer, load_records, write_records};
use synthetic_customers::ssr::{
    Distribution, average_distributions, expected_rating, similarities_to_distribution,
};

#[path = "props/gold.rs"]
mod gold;
#[path = "props/mix.rs"]
mod mix;
#[path = "props/records.rs"]
mod records;
#[path = "props/report.rs"]
mod report;
#[path = "props/ssr.rs"]
mod ssr;

use gold::Columns;
use mix::{Mix, Quota, Shuffle};
use records::Cut;
use report::Typed;
use ssr::{ManySets, OneSet};

// ---------------------------------------------------------------- generators

fn mixes() -> BoxGen<Mix> {
    mix::mix.with_shrink(mix::shrink_mix).boxed()
}

fn quotas() -> BoxGen<Quota> {
    mix::quota.with_shrink(mix::shrink_quota).boxed()
}

fn shuffles() -> BoxGen<Shuffle> {
    mix::shuffle.with_shrink(mix::shrink_shuffle).boxed()
}

fn one_sets() -> BoxGen<OneSet> {
    ssr::one_set.boxed()
}

fn many_sets() -> BoxGen<ManySets> {
    ssr::many_sets.with_shrink(ssr::shrink_many_sets).boxed()
}

fn any_columns() -> BoxGen<Columns> {
    gold::any_columns.with_shrink(gold::shrink_columns).boxed()
}

fn tied_columns() -> BoxGen<Columns> {
    gold::tied_columns.with_shrink(gold::shrink_columns).boxed()
}

fn saved_answers() -> BoxGen<Vec<SavedAnswer>> {
    records::records
        .with_shrink(
            |r: &Vec<SavedAnswer>, visit: &mut dyn FnMut(Vec<SavedAnswer>) -> _| {
                records::shrink_records(r, visit)
            },
        )
        .boxed()
}

fn cuts() -> BoxGen<Cut> {
    records::cut.with_shrink(records::shrink_cut).boxed()
}

fn typed_run_files() -> BoxGen<Typed> {
    report::typed.boxed()
}

// ---------------------------------------------------------------- config

/// Where a normal run replays and saves counterexamples: tracked, so a bug found once stays
/// checked on every run.
const REGRESSIONS: &str = ".ephyra/regressions";

/// Where a long run saves its counterexamples: ignored by git and never read by a normal run,
/// so a long run leaves no change a builder could commit by mistake.
const LONG_RUN_REGRESSIONS: &str = ".ephyra/long-runs";

/// The ignored test Ephyra adds for a property's long run is `__ephyra_check_<property>`, and
/// it builds its config from the same expression as the property. The test harness names the
/// thread a test runs on after the test, which is the only thing that tells the two apart.
fn regressions_dir() -> &'static str {
    let long_run = std::thread::current().name().is_some_and(|test| {
        test.rsplit("::")
            .next()
            .unwrap_or(test)
            .starts_with("__ephyra_check_")
    });
    if long_run {
        LONG_RUN_REGRESSIONS
    } else {
        REGRESSIONS
    }
}

/// The config of every property: `tests` inputs, with its counterexamples in the folder of the
/// run it's in ([`regressions_dir`]).
fn props(tests: u64) -> Config {
    Config::default()
        .tests(tests)
        .regressions_dir(regressions_dir())
}

/// A long run's counterexamples go to [`LONG_RUN_REGRESSIONS`]; a normal run's to the tracked
/// [`REGRESSIONS`], which it replays.
#[test]
fn long_runs_keep_their_counterexamples_out_of_the_tracked_regressions() {
    assert_eq!(props(1).regressions.dir, Path::new(REGRESSIONS));
    assert!(props(1).regressions.replay);
    for (thread, folder) in [
        (
            "props::__ephyra_check_shuffle_is_a_permutation",
            LONG_RUN_REGRESSIONS,
        ),
        (
            "__ephyra_check_shuffle_is_a_permutation",
            LONG_RUN_REGRESSIONS,
        ),
        ("shuffle_is_a_permutation", REGRESSIONS),
        ("a__ephyra_check_b", REGRESSIONS),
    ] {
        let dir = std::thread::Builder::new()
            .name(thread.into())
            .spawn(|| props(1).regressions.dir)
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(dir, Path::new(folder), "on thread {thread}");
    }
}

/// Every property takes its config from [`props`], so none has a long run that writes into the
/// tracked regressions.
#[test]
fn every_property_picks_its_regressions_folder() {
    let source = include_str!("props.rs");
    let attribute = concat!("#[ephyra", "::test(");
    let properties: Vec<&str> = source
        .lines()
        .filter(|l| l.trim_start().starts_with(attribute))
        .collect();
    assert!(
        properties.len() >= 12,
        "found {} properties",
        properties.len()
    );
    for line in properties {
        let config = &line.trim_start()[attribute.len()..];
        assert!(
            config.starts_with("config = props("),
            "a property without props(): {line}"
        );
    }
}

// ---------------------------------------------------------------- helpers

/// Every probability finite and at least 0, and all five adding up to 1.
fn check_distribution(d: &Distribution) -> TestResult {
    if let Some(p) = d.iter().find(|p| !(p.is_finite() && **p >= 0.0)) {
        return TestResult::fail(format!("probability {p} in {d:?}"));
    }
    let sum: f64 = d.iter().sum();
    TestResult::check((sum - 1.0).abs() <= 1e-12, format!("{d:?} sums to {sum}"))
}

fn check_rating(d: &Distribution) -> TestResult {
    let r = expected_rating(d);
    TestResult::check(
        (1.0..=5.0).contains(&r),
        format!("expected rating {r} of {d:?}"),
    )
}

// ---------------------------------------------------------------- 1. Customer mix

/// `quota_counts` splits exactly `n` customers, each value's count within 1 of its share of n.
#[ephyra::test(config = props(500), gen = quotas())]
fn quota_counts_add_up_to_n_and_stay_within_one_of_each_share(q: Quota) -> TestResult {
    classify(q.shares.len() == 1, "one value");
    classify(q.n == 0, "n = 0");
    classify(q.n > 100_000, "large n");
    let counts = quota_counts(&q.shares, q.n);
    if counts.len() != q.shares.len() {
        return TestResult::fail(format!(
            "{} counts for {} shares",
            counts.len(),
            q.shares.len()
        ));
    }
    let total: usize = counts.iter().sum();
    if total != q.n {
        return TestResult::fail(format!("counts {counts:?} add up to {total}, not {}", q.n));
    }
    for (c, s) in counts.iter().zip(&q.shares) {
        let off = (*c as f64 - s * q.n as f64).abs();
        if off >= 1.0 {
            return TestResult::fail(format!("count {c} is {off} away from share {s} of {}", q.n));
        }
    }
    TestResult::Pass
}

/// `sample` never panics, gives `n` customers with every attribute in the mix's order, and each
/// attribute's column holds each value exactly as many times as its quota says.
#[ephyra::test(config = props(300), gen = mixes())]
fn each_sampled_column_matches_its_quota(m: Mix) -> TestResult {
    classify(m.n == 0, "n = 0");
    classify(m.attributes.len() > 1, "several attributes");
    let mix = match CustomerMix::new(m.attributes.clone()) {
        Ok(mix) => mix,
        Err(e) => return TestResult::fail(format!("valid shares refused: {e}")),
    };
    let customers = mix.sample(m.n, &mut Rng::new(m.seed));
    if customers.len() != m.n {
        return TestResult::fail(format!("{} customers, not {}", customers.len(), m.n));
    }
    if let Some(c) = customers
        .iter()
        .find(|c| !c.attributes.keys().eq(mix.attributes().keys()))
    {
        return TestResult::fail(format!("customer with attributes {:?}", c.attributes));
    }
    for (attribute, values) in mix.attributes() {
        let shares: Vec<f64> = values.values().copied().collect();
        let quota = quota_counts(&shares, m.n);
        for (value, expected) in values.keys().zip(quota) {
            let got = customers
                .iter()
                .filter(|c| c.attributes[attribute] == *value)
                .count();
            if got != expected {
                return TestResult::fail(format!(
                    "`{attribute}` = `{value}` {got} times, its quota is {expected}"
                ));
            }
        }
    }
    TestResult::Pass
}

/// `Rng::shuffle` only reorders: the same items, as many times each, for any seed.
#[ephyra::test(config = props(500), gen = shuffles())]
fn shuffle_is_a_permutation(s: Shuffle) -> TestResult {
    let mut shuffled = s.items.clone();
    Rng::new(s.seed).shuffle(&mut shuffled);
    let (mut before, mut after) = (s.items.clone(), shuffled);
    before.sort_unstable();
    after.sort_unstable();
    TestResult::check(before == after, "the shuffle lost or doubled an item")
}

// ---------------------------------------------------------------- 2. SSR

/// Eq. 8 for one Anchor set gives a distribution, whatever the similarities (NaN, infinite or
/// all equal included) and ε.
#[ephyra::test(config = props(1000), gen = one_sets())]
fn one_anchor_set_gives_a_distribution(s: OneSet) -> TestResult {
    classify(s.similarities.iter().any(|x| x.is_nan()), "NaN");
    classify(
        s.similarities.iter().all(|x| *x == s.similarities[0]),
        "all equal",
    );
    classify(s.epsilon == 0.0, "ε = 0");
    check_distribution(&similarities_to_distribution(&s.similarities, s.epsilon))
}

/// Averaging Anchor sets gives a distribution, for any number of them (none included).
#[ephyra::test(config = props(1000), gen = many_sets())]
fn averaged_anchor_sets_give_a_distribution(m: ManySets) -> TestResult {
    classify(m.distributions.is_empty(), "no Anchor set");
    check_distribution(&average_distributions(&m.distributions))
}

/// The expected Purchase intent of one Anchor set's distribution is on the 1–5 scale.
#[ephyra::test(config = props(1000), gen = one_sets())]
fn expected_rating_of_one_anchor_set_is_between_1_and_5(s: OneSet) -> TestResult {
    check_rating(&similarities_to_distribution(&s.similarities, s.epsilon))
}

/// The expected Purchase intent of an averaged distribution is on the 1–5 scale.
#[ephyra::test(config = props(1000), gen = many_sets())]
fn expected_rating_of_averaged_anchor_sets_is_between_1_and_5(m: ManySets) -> TestResult {
    check_rating(&average_distributions(&m.distributions))
}

// ---------------------------------------------------------------- 3. Spearman

/// Spearman's ρ is a number in [−1, 1], for any two columns of one length.
#[ephyra::test(config = props(1000), gen = any_columns())]
fn spearman_is_between_minus_1_and_1(c: Columns) -> TestResult {
    let rho = spearman(&c.a, &c.b);
    TestResult::check(
        (-1.0..=1.0).contains(&rho),
        format!("ρ = {rho:e} (a {:?}, b {:?})", c.a, c.b),
    )
}

/// `ranks` gives each value 1 + the number of values below it, ties sharing their average
/// rank, as counting them one by one does (−0.0 and 0.0 tie).
#[ephyra::test(config = props(1000), gen = tied_columns())]
fn ranks_agree_with_counting_on_ties(c: Columns) -> TestResult {
    let doubled: Vec<f64> = ranks(&c.a).iter().map(|r| r * 2.0).collect();
    let oracle: Vec<f64> = gold::doubled_ranks(&c.a)
        .into_iter()
        .map(|r| r as f64)
        .collect();
    TestResult::check(
        doubled == oracle,
        format!("2 × ranks {doubled:?}, counted {oracle:?}"),
    )
}

/// Spearman's ρ on columns full of ties agrees with Pearson's r of the counted ranks, computed
/// exactly in integers.
#[ephyra::test(config = props(1000), gen = tied_columns())]
fn spearman_agrees_with_an_exact_oracle_on_ties(c: Columns) -> TestResult {
    let rho = spearman(&c.a, &c.b);
    let oracle = gold::pearson_exact(&gold::doubled_ranks(&c.a), &gold::doubled_ranks(&c.b));
    TestResult::check(
        (rho - oracle).abs() <= 1e-12,
        format!("ρ = {rho}, the oracle says {oracle}"),
    )
}

// ---------------------------------------------------------------- 4. the report

/// Whatever is typed in a run file, "What was tested" and "Who was asked" keep their shape in
/// both reports: no heading and no tag of its own, and each Concept's text reads back as typed.
#[ephyra::test(config = props(300), gen = typed_run_files())]
fn typed_text_reads_back_as_typed_and_adds_nothing_to_a_report(t: Typed) -> TestResult {
    let analysis = |t: &Typed| -> Analysis { analyse(&t.run_file(), "local", 1, None, &[]) };
    let texts: Vec<String> = t
        .concepts
        .iter()
        .map(|(_, text)| text.trim().replace("\r\n", "\n").replace('\r', "\n"))
        .collect();
    classify(texts.iter().any(|t| t.contains('\n')), "several lines");

    // Nobody has answered, so nothing typed comes before the first of these headings.
    let md = markdown(&analysis(&t));
    let from = md.find("\n## What was tested\n").unwrap();
    let to = md.rfind("\n## Purchase intent per Concept\n").unwrap();
    let lines: Vec<&str> = md[from..to].split(['\n', '\r']).collect();
    let headings = lines.iter().filter(|l| l.starts_with('#')).count();
    if headings != texts.len() + 2 || md[from..to].contains('<') {
        return TestResult::fail(format!("a heading or a tag of its own: {}", &md[from..to]));
    }
    let quoted: Vec<&str> = lines
        .iter()
        .filter_map(|l| l.strip_prefix("> ")?.strip_suffix("  "))
        .collect();
    let read = quoted.join("\n").replace("&lt;", "<").replace("&gt;", ">");
    if read != texts.join("\n") {
        return TestResult::fail(format!("report.md reads {read:?}, typed {texts:?}"));
    }

    let page = html(&analysis(&t));
    let plain = html(&analysis(&t.in_plain_words()));
    if page.matches('<').count() != plain.matches('<').count() {
        return TestResult::fail(format!("a tag of its own: {page}"));
    }
    let read = page
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&");
    TestResult::check(
        texts.iter().all(|text| read.contains(text)),
        format!("report.html reads {read}, typed {texts:?}"),
    )
}

// ---------------------------------------------------------------- 5. the data file

fn data_file() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("answers.jsonl");
    (dir, path)
}

/// Writing the saved answers then loading them gives them back exactly.
#[ephyra::test(config = props(300), gen = saved_answers())]
fn written_answers_load_back_unchanged(r: Vec<SavedAnswer>) -> TestResult {
    classify(r.is_empty(), "no answers");
    let (_dir, path) = data_file();
    write_records(&path, &r).unwrap();
    match load_records(&path) {
        Ok(loaded) => TestResult::check(loaded == r, format!("loaded {loaded:?}")),
        Err(e) => TestResult::fail(format!("{e:#}")),
    }
}

/// The saved answers written, then the last line cut by an interruption at byte `at` of it.
/// Returns the answers that must load back: every one but the last.
fn write_and_cut(c: &Cut, path: &Path, between_characters: bool) -> Vec<SavedAnswer> {
    write_records(path, &c.records).unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    let body = text.strip_suffix('\n').unwrap();
    let start = body.rfind('\n').map_or(0, |i| i + 1);
    let last = &body[start..];
    let mut at = ((c.at * last.len() as f64) as usize).min(last.len() - 1);
    if between_characters {
        while !last.is_char_boundary(at) {
            at -= 1;
        }
    }
    std::fs::write(path, &text.as_bytes()[..start + at]).unwrap();
    c.records[..c.records.len() - 1].to_vec()
}

/// A last line cut short anywhere, even inside a character's bytes (an interrupted append of
/// an answer with an accent or an emoji), is skipped and every earlier answer loads.
#[ephyra::test(config = props(300), gen = cuts())]
fn a_last_line_cut_at_any_byte_is_ignored(c: Cut) -> TestResult {
    let (_dir, path) = data_file();
    let kept = write_and_cut(&c, &path, false);
    match load_records(&path) {
        Ok(loaded) => TestResult::check(loaded == kept, format!("loaded {loaded:?}")),
        Err(e) => TestResult::fail(format!("{e:#}")),
    }
}

/// A last line cut short between two characters is skipped and every earlier answer loads.
#[ephyra::test(config = props(300), gen = cuts())]
fn a_last_line_cut_between_characters_is_ignored(c: Cut) -> TestResult {
    let (_dir, path) = data_file();
    let kept = write_and_cut(&c, &path, true);
    match load_records(&path) {
        Ok(loaded) => TestResult::check(loaded == kept, format!("loaded {loaded:?}")),
        Err(e) => TestResult::fail(format!("{e:#}")),
    }
}

/// Only an unfinished last line may be skipped: a byte that is never valid text, put anywhere
/// in a line that ends with a newline (the last one too), is an error that names the line.
#[ephyra::test(config = props(300), gen = cuts())]
fn invalid_text_in_a_finished_line_is_an_error(c: Cut) -> TestResult {
    let (_dir, path) = data_file();
    write_records(&path, &c.records).unwrap();
    let mut bytes = std::fs::read(&path).unwrap();
    let at = ((c.at * bytes.len() as f64) as usize).min(bytes.len() - 1);
    let line = 1 + bytes[..at].iter().filter(|&&b| b == b'\n').count();
    bytes.insert(at, 0xff);
    std::fs::write(&path, bytes).unwrap();
    match load_records(&path) {
        Ok(loaded) => TestResult::fail(format!("loaded {loaded:?}")),
        Err(e) => TestResult::check(
            format!("{e:#}").contains(&format!("line {line} of")),
            format!("line {line}: {e:#}"),
        ),
    }
}
