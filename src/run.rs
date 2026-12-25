//! The run command: sample Synthetic customers, ask each, score, report;
//! resume a stopped run without asking anyone twice.

use crate::anchors::AnchorSet;
use crate::customer_mix::{Rng, SyntheticCustomer};
use crate::embedder::Embedder;
use crate::interrupt;
use crate::respondent::{Respondent, TryAgain};
use crate::run_file::{Concept, RunFile};
use crate::ssr::{self, Distribution, SsrScorer};
use crate::{report, report_html};
use anyhow::{Context, Result, anyhow, bail};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

pub const REPORT_FILE: &str = "report.md";
pub const HTML_FILE: &str = "report.html";
pub const DATA_FILE: &str = "answers.jsonl";
pub const RUN_FILE_COPY: &str = "run.toml";
/// What a resumed run needs besides the run file: the seed that picked the
/// Synthetic customers, so a resume asks exactly the same ones.
pub const STATE_FILE: &str = "run-state.json";
/// Locked for as long as a survey or a re-score writes to the results folder.
/// The system lets go of it when the program ends, however it ends, so the
/// empty file can stay.
const LOCK_FILE: &str = ".lock";

/// A scored answer: one Synthetic customer's answer and its score.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnswerRecord {
    pub concept: String,
    /// 1-based position of the customer within the Concept.
    pub customer: usize,
    pub attributes: IndexMap<String, String>,
    pub answer: String,
    /// Probability of Purchase intent 1 to 5.
    pub distribution: Distribution,
    pub expected_rating: f64,
}

/// One line of the data file. An answer is saved as soon as it arrives,
/// before it is scored, so a Scorer failure (network, key, rate limit) never
/// loses an answer already paid for; a resume scores the saved ones.
///
/// Public, with [`load_records`] and [`write_records`], only so the property
/// tests (`tests/props.rs`) can round-trip the data file.
#[doc(hidden)]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SavedAnswer {
    pub concept: String,
    pub customer: usize,
    pub attributes: IndexMap<String, String>,
    pub answer: String,
    /// Missing until the answer is scored.
    #[serde(flatten)]
    pub score: Option<Score>,
}

#[doc(hidden)]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Score {
    pub distribution: Distribution,
    pub expected_rating: f64,
}

impl Score {
    fn new(distribution: Distribution) -> Self {
        Self {
            expected_rating: ssr::expected_rating(&distribution),
            distribution,
        }
    }
}

impl SavedAnswer {
    fn record(&self) -> Option<AnswerRecord> {
        let score = self.score.as_ref()?;
        Some(AnswerRecord {
            concept: self.concept.clone(),
            customer: self.customer,
            attributes: self.attributes.clone(),
            answer: self.answer.clone(),
            distribution: score.distribution,
            expected_rating: score.expected_rating,
        })
    }
}

/// The scored answers, for the report.
fn scored(saved: &[SavedAnswer]) -> Vec<AnswerRecord> {
    saved.iter().filter_map(SavedAnswer::record).collect()
}

/// Answers scored per Scorer call during a run: a hosted Scorer then needs
/// one request per this many answers.
const SCORE_BATCH: usize = 32;

/// How many times a customer is asked when the call fails in a way another try
/// can fix.
const TRIES: u32 = 4;

/// The pause before a customer is asked again; the next ones are three times
/// longer each (5, 15 and 45 seconds).
pub const RETRY_PAUSE: Duration = Duration::from_secs(5);

/// Score the answers at `pending` (indexes into `saved`) in one call.
fn score_pending(
    scorer: &SsrScorer<'_>,
    saved: &mut [SavedAnswer],
    pending: &[usize],
) -> Result<()> {
    let texts: Vec<&str> = pending.iter().map(|&i| saved[i].answer.as_str()).collect();
    let distributions = scorer.score_many(&texts)?;
    for (&i, d) in pending.iter().zip(distributions) {
        saved[i].score = Some(Score::new(d));
    }
    Ok(())
}

#[derive(Debug, Serialize, Deserialize)]
struct RunState {
    seed: u64,
    /// UTC date the run started, `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    date: Option<String>,
    /// The Scorer that scored the saved answers, when it is not the run
    /// file's (after a re-score with another Scorer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scorer: Option<String>,
}

pub struct RunOutput {
    pub report: PathBuf,
    pub data: PathBuf,
    /// Set when the optional HTML report was written.
    pub html: Option<PathBuf>,
}

/// Everything a run needs besides the run file; tests swap in fakes here.
pub struct RunSetup<'a> {
    pub respondent: &'a dyn Respondent,
    pub embedder: &'a dyn Embedder,
    pub anchor_sets: Vec<AnchorSet>,
    pub epsilon: f64,
    /// Seed for a new run; a resumed run reuses the seed it started with.
    pub seed: u64,
    /// Continue the run already in the output folder, asking only the
    /// Synthetic customers who have not answered yet.
    pub resume: bool,
    /// Also write the self-contained HTML report.
    pub html: bool,
    /// The first pause before a failed call is tried again: [`RETRY_PAUSE`].
    pub retry_pause: Duration,
}

/// Keep every other survey out of the results folder until the returned file is
/// dropped. Each one writes the whole data file from its own copy, so of two
/// side by side the last to write would throw the other's answers away.
fn lock(out_dir: &Path, then: &str) -> Result<std::fs::File> {
    let path = out_dir.join(LOCK_FILE);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    // Any other error means that this file system has no locks: go on without.
    if let Err(std::fs::TryLockError::WouldBlock) = file.try_lock() {
        bail!(
            "another survey is still writing to {}. Wait for it to end, or stop it with \
             Ctrl-C, then run the same command {then}.",
            out_dir.display()
        );
    }
    Ok(file)
}

/// Ask every Synthetic customer not yet answered, `concurrency` at a time,
/// appending each answer to the data file as it arrives (before scoring
/// it), score the answers in batches, then write the report. A call that fails
/// in a way another try can fix is made again after a pause. If a customer's
/// call or the Scorer still fails (a usage limit, a bad key, a network that
/// stays down), the run stops asking, keeps every answer received, writes the
/// report from the scored ones (marked as a short sample), and the error says
/// how to resume. A resume first scores the saved answers that were not scored
/// yet.
pub fn run(
    run_file: &RunFile,
    run_file_text: &str,
    setup: RunSetup<'_>,
    out_dir: &Path,
) -> Result<RunOutput> {
    std::fs::create_dir_all(out_dir)
        .with_context(|| format!("cannot create output folder {}", out_dir.display()))?;
    let _lock = lock(out_dir, "with --resume")?;
    let data_path = out_dir.join(DATA_FILE);
    let state_path = out_dir.join(STATE_FILE);
    let has_answers = std::fs::metadata(&data_path).is_ok_and(|m| m.len() > 0);

    let (seed, date, saved_scorer, mut saved) = if has_answers {
        if !setup.resume {
            bail!(
                "{} already holds answers from an earlier run: pass --resume to continue \
                 that run, or choose another --out folder",
                out_dir.display()
            );
        }
        let saved = std::fs::read_to_string(out_dir.join(RUN_FILE_COPY)).unwrap_or_default();
        if saved != run_file_text {
            bail!(
                "cannot resume: the run file has changed since the run in {} started \
                 (its copy is {}); undo the change, or choose another --out folder",
                out_dir.display(),
                out_dir.join(RUN_FILE_COPY).display()
            );
        }
        let state: RunState = std::fs::read_to_string(&state_path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .with_context(|| {
                format!(
                    "cannot resume: {} is missing or invalid",
                    state_path.display()
                )
            })?;
        if state
            .scorer
            .as_deref()
            .is_some_and(|s| s != setup.embedder.name())
        {
            bail!(
                "cannot resume: the saved answers were re-scored with the `{}` Scorer, \
                 but this run uses `{}`. Re-score again with `report --rescore` first, or \
                 choose another --out folder",
                state.scorer.unwrap_or_default(),
                setup.embedder.name()
            );
        }
        (
            state.seed,
            state.date,
            state.scorer,
            load_records(&data_path)?,
        )
    } else {
        (setup.seed, Some(today_utc()), None, Vec::new())
    };

    let scorer = SsrScorer::new(setup.embedder, &setup.anchor_sets, setup.epsilon)?;

    // The same seed always gives the same Synthetic customers, so a resume
    // asks exactly the ones missing from the data file.
    let mut rng = Rng::new(seed);
    let customers: Vec<Vec<SyntheticCustomer>> = run_file
        .concepts
        .iter()
        .map(|_| {
            run_file
                .customer_mix
                .sample(run_file.customers_per_concept, &mut rng)
        })
        .collect();
    let mut done: HashSet<(String, usize)> = HashSet::new();
    for r in &saved {
        let expected = run_file
            .concepts
            .iter()
            .position(|c| c.name == r.concept)
            .and_then(|ci| customers[ci].get(r.customer.wrapping_sub(1)));
        match expected {
            Some(c) if c.attributes == r.attributes => {}
            _ => bail!(
                "cannot resume: customer {} of Concept `{}` in {} does not match this run",
                r.customer,
                r.concept,
                data_path.display()
            ),
        }
        if !done.insert((r.concept.clone(), r.customer)) {
            bail!(
                "cannot resume: customer {} of Concept `{}` appears twice in {}",
                r.customer,
                r.concept,
                data_path.display()
            );
        }
    }
    // Only now, with the earlier answers checked, touch the output folder.
    // A report left from an earlier run must not sit next to new answers.
    let old_report = out_dir.join(REPORT_FILE);
    if old_report.exists() {
        std::fs::remove_file(&old_report)
            .with_context(|| format!("cannot remove old {}", old_report.display()))?;
    }
    std::fs::write(out_dir.join(RUN_FILE_COPY), run_file_text)
        .context("cannot save a copy of the run file")?;
    std::fs::write(
        &state_path,
        serde_json::to_string(&RunState {
            seed,
            date: date.clone(),
            scorer: saved_scorer,
        })?,
    )
    .with_context(|| format!("cannot write {}", state_path.display()))?;
    // Rewrite the kept answers, dropping a line cut short by an interruption.
    write_records(&data_path, &saved)?;

    // Answers saved by an earlier run but not scored (its Scorer failed)
    // are scored first, without asking those customers again.
    let unscored: Vec<usize> = (0..saved.len())
        .filter(|&i| saved[i].score.is_none())
        .collect();
    if !unscored.is_empty() {
        eprintln!(
            "Scoring {} saved answers that were not scored yet.",
            unscored.len()
        );
        if let Err(e) = score_pending(&scorer, &mut saved, &unscored) {
            // Keep a report of what is scored, as after any stopped run.
            write_reports(
                out_dir,
                run_file,
                setup.embedder.name(),
                seed,
                date.as_deref(),
                &scored(&saved),
                setup.html,
            )?;
            return Err(e.context(format!(
                "cannot score the {} saved answers that were not scored yet; they stay \
                 saved in {}, so run the same command with --resume again later",
                unscored.len(),
                data_path.display()
            )));
        }
        write_records(&data_path, &saved)?;
    }

    let jobs: Vec<(usize, usize)> = run_file
        .concepts
        .iter()
        .enumerate()
        .flat_map(|(ci, c)| {
            let done = &done;
            (0..run_file.customers_per_concept)
                .filter(move |i| !done.contains(&(c.name.clone(), i + 1)))
                .map(move |i| (ci, i))
        })
        .collect();

    let total = run_file.concepts.len() * run_file.customers_per_concept;
    let already = total - jobs.len();
    let workers = run_file.concurrency.min(jobs.len());
    if jobs.is_empty() {
        eprintln!("All {total} Synthetic customers have already answered.");
    } else {
        let rounds = jobs.len().div_ceil(workers);
        let estimate = rounds as f64 * setup.respondent.seconds_per_answer();
        let resumed = if already > 0 {
            format!(" ({already} already answered)")
        } else {
            String::new()
        };
        eprintln!(
            "Asking {} of {total} Synthetic customers{resumed}, {workers} at a time: \
             {}.",
            jobs.len(),
            human_duration(estimate)
        );
        if let Some(variable) = setup.respondent.paying_key() {
            eprintln!(
                "warning: these {} calls, and any that have to be made again, are billed to the \
                 API key in the {variable} environment variable, not to your subscription. To use \
                 your subscription, press Ctrl-C, remove that variable and run the same command \
                 with --resume.",
                jobs.len()
            );
        }
    }

    let data = std::sync::Mutex::new(std::io::BufWriter::new(
        std::fs::OpenOptions::new()
            .append(true)
            .open(&data_path)
            .with_context(|| format!("cannot write {}", data_path.display()))?,
    ));
    // Append lines to the data file and flush. Each worker saves its
    // customer's answer, unscored, the moment it arrives, so an answer is on
    // disk even while scoring is slow or failing; scored lines are appended
    // once a batch is scored. A reload keeps the scored line of a customer
    // saved twice.
    let append = |answers: &[&SavedAnswer]| -> Result<()> {
        let mut data = data
            .lock()
            .map_err(|_| anyhow::anyhow!("the data file writer failed"))?;
        for a in answers {
            serde_json::to_writer(&mut *data, a)?;
            data.write_all(b"\n")?;
        }
        data.flush()?;
        Ok(())
    };
    let mut failure: Option<anyhow::Error> = None;
    let mut scorer_failed = false;
    let started = Instant::now();
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let asking = Arc::new(interrupt::asking());
    std::thread::scope(|scope| {
        let (tx, rx) = mpsc::channel::<Result<SavedAnswer>>();
        for _ in 0..workers {
            let tx = tx.clone();
            let asking = Arc::clone(&asking);
            let (jobs, next, stop, customers, append) = (&jobs, &next, &stop, &customers, &append);
            scope.spawn(move || {
                let _asking = asking;
                while !stop.load(Ordering::SeqCst) {
                    let j = next.fetch_add(1, Ordering::SeqCst);
                    let Some(&(ci, i)) = jobs.get(j) else { break };
                    let concept = &run_file.concepts[ci];
                    let customer = &customers[ci][i];
                    let Some(answer) = ask(
                        setup.respondent,
                        setup.retry_pause,
                        concept,
                        i,
                        customer,
                        stop,
                    ) else {
                        break;
                    };
                    let saved = answer.and_then(|answer| {
                        let line = SavedAnswer {
                            concept: concept.name.clone(),
                            customer: i + 1,
                            attributes: customer.attributes.clone(),
                            answer,
                            score: None,
                        };
                        append(&[&line])?;
                        Ok(line)
                    });
                    if saved.is_err() {
                        // Before this worker takes another customer.
                        stop.store(true, Ordering::SeqCst);
                    }
                    if tx.send(saved).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        drop(asking);

        let mut pending: Vec<usize> = Vec::new();
        let score_batch = |saved: &mut Vec<SavedAnswer>, pending: &mut Vec<usize>| -> Result<()> {
            let batch = std::mem::take(pending);
            score_pending(&scorer, saved, &batch)?;
            let lines: Vec<&SavedAnswer> = batch.iter().map(|&i| &saved[i]).collect();
            append(&lines)
        };
        let mut answered = 0;
        let mut last_shown = None;
        for line in rx {
            let result = line.and_then(|line| {
                saved.push(line);
                pending.push(saved.len() - 1);
                answered += 1;
                show_progress(
                    already + answered,
                    total,
                    answered,
                    jobs.len(),
                    started,
                    &mut last_shown,
                );
                if !scorer_failed && pending.len() >= SCORE_BATCH {
                    score_batch(&mut saved, &mut pending).inspect_err(|_| {
                        scorer_failed = true;
                    })
                } else {
                    Ok(())
                }
            });
            if let Err(e) = result {
                stop.store(true, Ordering::SeqCst);
                if failure.is_none() {
                    failure = Some(e);
                }
            }
        }
        if !scorer_failed
            && !pending.is_empty()
            && let Err(e) = score_batch(&mut saved, &mut pending)
        {
            failure.get_or_insert(e);
        }
    });
    drop(data);

    // Keep the data file in a stable order: by Concept, then customer, one
    // line per customer.
    saved.sort_by_key(|r| {
        let ci = run_file.concepts.iter().position(|c| c.name == r.concept);
        (ci, r.customer)
    });
    write_records(&data_path, &saved)?;
    let records = scored(&saved);
    let unscored = saved.len() - records.len();

    let (report_path, html_path) = write_reports(
        out_dir,
        run_file,
        setup.embedder.name(),
        seed,
        date.as_deref(),
        &records,
        setup.html,
    )?;

    if let Some(e) = failure {
        let not_scored = if unscored > 0 {
            format!(
                " ({unscored} of them saved but not scored yet: the report leaves them out \
                 until a resume scores them)"
            )
        } else {
            String::new()
        };
        return Err(e.context(format!(
            "the run stopped with {} of {total} Synthetic customers answered{not_scored}; \
             their answers are kept and {} is marked as a short sample. \
             Run the same command with --resume to score the saved answers and ask only \
             the missing customers",
            saved.len(),
            report_path.display()
        )));
    }
    Ok(RunOutput {
        report: report_path,
        data: data_path,
        html: html_path,
    })
}

/// Ask one Synthetic customer, up to [`TRIES`] times when the call fails in a
/// way another try can fix. `None` when another customer's error stops the run
/// before they answer.
fn ask(
    respondent: &dyn Respondent,
    first_pause: Duration,
    concept: &Concept,
    index: usize,
    customer: &SyntheticCustomer,
    stop: &AtomicBool,
) -> Option<Result<String>> {
    let who = format!("customer {} of Concept `{}`", index + 1, concept.name);
    let mut pause = first_pause;
    let mut tries = 1;
    loop {
        if interrupt::pressed() {
            return Some(Err(anyhow!("you pressed Ctrl-C")));
        }
        let e = match respondent.answer(concept, index, customer) {
            // The call did not fail: it was stopped.
            Err(_) if interrupt::pressed() => continue,
            Err(e) if e.is::<TryAgain>() => e,
            answer => return Some(answer.context(who)),
        };
        if tries == TRIES {
            return Some(Err(e.context(format!("{who}: gave up after {TRIES} tries"))));
        }
        eprintln!("{who}: {e:#} (trying again in {} seconds)", pause.as_secs());
        let until = Instant::now() + pause;
        while Instant::now() < until && !stop.load(Ordering::SeqCst) && !interrupt::pressed() {
            std::thread::sleep(Duration::from_millis(50));
        }
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        pause *= 3;
        tries += 1;
    }
}

/// Write `report.md`, and `report.html` when asked (an old one is removed so
/// it never sits next to a newer report.md).
fn write_reports(
    out_dir: &Path,
    run_file: &RunFile,
    scorer_name: &str,
    seed: u64,
    date: Option<&str>,
    records: &[AnswerRecord],
    html: bool,
) -> Result<(PathBuf, Option<PathBuf>)> {
    let analysis = report::analyse(run_file, scorer_name, seed, date, records);
    let report_path = out_dir.join(REPORT_FILE);
    std::fs::write(&report_path, report::markdown(&analysis))
        .with_context(|| format!("cannot write {}", report_path.display()))?;
    let html_path = out_dir.join(HTML_FILE);
    // An existing HTML page is kept in step with report.md.
    if html || html_path.exists() {
        std::fs::write(&html_path, report_html::html(&analysis))
            .with_context(|| format!("cannot write {}", html_path.display()))?;
        Ok((report_path, Some(html_path)))
    } else {
        Ok((report_path, None))
    }
}

/// Re-score (when `rescore` is given) and re-report a saved output folder
/// from its `answers.jsonl` and `run.toml`, asking no Synthetic customer.
pub fn rebuild_report(
    out_dir: &Path,
    rescore: Option<(&SsrScorer<'_>, &str)>,
    html: bool,
) -> Result<RunOutput> {
    let run_text = std::fs::read_to_string(out_dir.join(RUN_FILE_COPY)).with_context(|| {
        format!(
            "{} has no {RUN_FILE_COPY}: it is not the output folder of a run",
            out_dir.display()
        )
    })?;
    let run_file = RunFile::parse(&run_text)
        .with_context(|| format!("invalid {}", out_dir.join(RUN_FILE_COPY).display()))?;
    // A re-score writes the data file. A plain report only reads it, so it is
    // welcome during a survey.
    let _lock = rescore
        .is_some()
        .then(|| lock(out_dir, "again"))
        .transpose()?;
    let data_path = out_dir.join(DATA_FILE);
    let mut saved = load_records(&data_path)?;
    let state_path = out_dir.join(STATE_FILE);
    let mut state: RunState = std::fs::read_to_string(&state_path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .with_context(|| format!("{} is missing or invalid", state_path.display()))?;
    if let Some((scorer, scorer_name)) = rescore {
        let all: Vec<usize> = (0..saved.len()).collect();
        score_pending(scorer, &mut saved, &all)?;
        write_records(&data_path, &saved)?;
        state.scorer = Some(scorer_name.to_string());
        std::fs::write(&state_path, serde_json::to_string(&state)?)
            .with_context(|| format!("cannot write {}", state_path.display()))?;
    }
    let scorer_name = state
        .scorer
        .clone()
        .unwrap_or_else(|| run_file.scorer.as_str().to_string());
    let records = scored(&saved);
    if records.len() < saved.len() {
        eprintln!(
            "warning: {} saved answers are not scored yet and are left out of the report; \
             `run --resume` scores them (or `report --rescore` re-scores everything)",
            saved.len() - records.len()
        );
    }
    let (report, html) = write_reports(
        out_dir,
        &run_file,
        &scorer_name,
        state.seed,
        state.date.as_deref(),
        &records,
        html,
    )?;
    Ok(RunOutput {
        report,
        data: data_path,
        html,
    })
}

/// Today's UTC date as `YYYY-MM-DD`.
pub fn today_utc() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    civil_date((secs / 86_400) as i64)
}

/// Days since 1970-01-01 to `YYYY-MM-DD` (Howard Hinnant's algorithm).
fn civil_date(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Read the data file, skipping a last line cut short by an interruption. It
/// is read as bytes, because the cut can fall inside a character (an accent,
/// an emoji), which leaves a file that is not valid text.
/// A customer saved twice (unscored, then scored) keeps one line, the scored
/// one; two different answers for one customer are an error.
#[doc(hidden)]
pub fn load_records(path: &Path) -> Result<Vec<SavedAnswer>> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let lines: Vec<&[u8]> = bytes
        .split(|&b| b == b'\n')
        .filter(|l| !l.trim_ascii().is_empty())
        .collect();
    let mut records: Vec<SavedAnswer> = Vec::new();
    let mut seen: std::collections::HashMap<(String, usize), usize> =
        std::collections::HashMap::new();
    for (n, line) in lines.iter().enumerate() {
        let r: SavedAnswer = match serde_json::from_slice(line) {
            Ok(r) => r,
            Err(_) if n + 1 == lines.len() && !bytes.ends_with(b"\n") => continue,
            Err(e) => {
                return Err(e).with_context(|| {
                    format!(
                        "cannot resume: line {} of {} is invalid",
                        n + 1,
                        path.display()
                    )
                });
            }
        };
        match seen.get(&(r.concept.clone(), r.customer)) {
            Some(&k) => {
                let kept = &mut records[k];
                if kept.answer != r.answer || kept.attributes != r.attributes {
                    bail!(
                        "cannot resume: customer {} of Concept `{}` appears twice in {}",
                        r.customer,
                        r.concept,
                        path.display()
                    );
                }
                if r.score.is_some() {
                    kept.score = r.score;
                }
            }
            None => {
                seen.insert((r.concept.clone(), r.customer), records.len());
                records.push(r);
            }
        }
    }
    Ok(records)
}

/// Write the data file whole, through a temporary file, so an interruption
/// never leaves it half written.
#[doc(hidden)]
pub fn write_records(path: &Path, records: &[SavedAnswer]) -> Result<()> {
    let tmp = path.with_extension("jsonl.tmp");
    let mut out = std::io::BufWriter::new(
        std::fs::File::create(&tmp).with_context(|| format!("cannot write {}", tmp.display()))?,
    );
    for r in records {
        serde_json::to_writer(&mut out, r)?;
        out.write_all(b"\n")?;
    }
    out.flush()?;
    drop(out);
    std::fs::rename(&tmp, path).with_context(|| format!("cannot write {}", path.display()))
}

/// One progress line on stderr each time another 5% of the run is answered
/// (every answer on small runs), with the time left at the pace so far.
fn show_progress(
    done: usize,
    total: usize,
    answered: usize,
    to_ask: usize,
    started: Instant,
    last_shown: &mut Option<usize>,
) {
    let step = (total / 20).max(1);
    let bucket = done / step;
    if done != total && *last_shown == Some(bucket) {
        return;
    }
    *last_shown = Some(bucket);
    let per_answer = started.elapsed().as_secs_f64() / answered as f64;
    let left = per_answer * (to_ask - answered) as f64;
    let eta = if done == total {
        String::new()
    } else {
        format!(", {} left", human_duration(left))
    };
    eprintln!(
        "Answered {done}/{total} ({}%){eta}",
        done * 100 / total.max(1)
    );
}

fn human_duration(seconds: f64) -> String {
    let minutes = (seconds / 60.0).round() as u64;
    match minutes {
        0 => "under a minute".to_string(),
        1 => "about 1 minute".to_string(),
        m if m < 60 => format!("about {m} minutes"),
        m => format!("about {} h {:02} min", m / 60, m % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anchors::anchor_sets;
    use crate::embedder::FakeEmbedder;

    /// Answers customer `i` with what the function gives for `i`.
    struct Scripted<F: Fn(usize) -> Result<String> + Send + Sync>(F);

    impl<F: Fn(usize) -> Result<String> + Send + Sync> Respondent for Scripted<F> {
        fn answer(&self, _: &Concept, index: usize, _: &SyntheticCustomer) -> Result<String> {
            (self.0)(index)
        }
    }

    /// The error of a run with these customers, all asked at the same time.
    fn failed_run(customers: usize, respondent: &dyn Respondent, retry_pause: Duration) -> String {
        let text = format!(
            "scorer = \"fake\"\ncustomers_per_concept = {customers}\nconcurrency = {customers}\n\
             [[concepts]]\nname = \"Mint\"\ntext = \"A mint toothpaste.\"\n\
             [customer_mix.gender]\n\"woman\" = 1.0\n"
        );
        let anchor_sets = anchor_sets();
        let setup = RunSetup {
            respondent,
            embedder: &FakeEmbedder::new(&anchor_sets),
            anchor_sets,
            epsilon: ssr::DEFAULT_EPSILON,
            seed: 1,
            resume: false,
            html: false,
            retry_pause,
        };
        let dir = tempfile::TempDir::new().unwrap();
        let run_file = RunFile::parse(&text).unwrap();
        match run(&run_file, &text, setup, dir.path()) {
            Ok(_) => panic!("the run should fail"),
            Err(e) => format!("{e:#}"),
        }
    }

    #[test]
    fn a_call_that_keeps_failing_is_given_up_after_four_tries() {
        let calls = AtomicUsize::new(0);
        let respondent = Scripted(|_| {
            calls.fetch_add(1, Ordering::SeqCst);
            Err(TryAgain("Request timed out".into()).into())
        });
        let e = failed_run(1, &respondent, Duration::ZERO);
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        assert!(
            e.contains("gave up after 4 tries: Request timed out"),
            "{e}"
        );
        assert!(e.contains("--resume"), "{e}");
    }

    #[test]
    fn a_usage_limit_ends_the_pause_of_another_customer_without_a_new_call() {
        let calls = AtomicUsize::new(0);
        let both_asked = std::sync::Barrier::new(2);
        let respondent = Scripted(|index| {
            if calls.fetch_add(1, Ordering::SeqCst) < 2 {
                both_asked.wait();
            }
            if index == 0 {
                return Err(TryAgain("Request timed out".into()).into());
            }
            bail!("usage limit reached")
        });
        let started = Instant::now();
        let e = failed_run(2, &respondent, Duration::from_secs(20));
        assert!(started.elapsed() < Duration::from_secs(10), "{e}");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!(e.contains("usage limit reached"), "{e}");
    }

    #[test]
    fn a_customer_saved_unscored_then_scored_loads_once_scored() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("answers.jsonl");
        let raw =
            r#"{"concept":"A","customer":1,"attributes":{"age":"young"},"answer":"I'd buy it"}"#;
        let scored = r#"{"concept":"A","customer":1,"attributes":{"age":"young"},"answer":"I'd buy it","distribution":[0.0,0.0,0.0,0.0,1.0],"expected_rating":5.0}"#;
        let other = r#"{"concept":"A","customer":2,"attributes":{"age":"old"},"answer":"No"}"#;
        std::fs::write(&path, format!("{raw}\n{other}\n{scored}\n{raw}\n")).unwrap();
        let records = load_records(&path).unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].customer, 1);
        assert_eq!(records[0].score.as_ref().unwrap().expected_rating, 5.0);
        assert!(records[1].score.is_none());

        let changed = raw.replace("I'd buy it", "Never");
        std::fs::write(&path, format!("{raw}\n{changed}\n")).unwrap();
        let err = load_records(&path).unwrap_err().to_string();
        assert!(err.contains("appears twice"), "{err}");
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil_date(0), "1970-01-01");
        assert_eq!(civil_date(19_723), "2024-01-01");
        assert_eq!(civil_date(11_016), "2000-02-29");
    }
}
