<a id="readme-top"></a>

[![Contributors][contributors-shield]][contributors-url]
[![Forks][forks-shield]][forks-url]
[![Stars][stars-shield]][stars-url]
[![Issues][issues-shield]][issues-url]
[![Apache-2.0 License][license-shield]][license-url]

<br />
<div align="center">
  <h1 align="center">synthetic-customers</h1>

  <p align="center">
    Test a product idea on AI-played customers before you pay for a real survey.
    <br />
    <a href="docs/install.md"><strong>Install guide »</strong></a>
    &middot;
    <a href="https://github.com/edouard38000/synthetic-customers/issues/new">Report a bug</a>
    &middot;
    <a href="https://github.com/edouard38000/synthetic-customers/issues/new">Request a feature</a>
  </p>
</div>

<details>
  <summary>Table of Contents</summary>
  <ol>
    <li>
      <a href="#about-the-project">About The Project</a>
      <ul>
        <li><a href="#what-this-is-and-isnt">What this is, and isn't</a></li>
        <li><a href="#built-with">Built With</a></li>
      </ul>
    </li>
    <li>
      <a href="#getting-started">Getting Started</a>
      <ul>
        <li><a href="#prerequisites">Prerequisites</a></li>
        <li><a href="#installation">Installation</a></li>
        <li><a href="#if-a-command-is-not-found">If a command is not found</a></li>
      </ul>
    </li>
    <li><a href="#usage">Usage</a></li>
    <li><a href="#roadmap">Roadmap</a></li>
    <li><a href="#contributing">Contributing</a></li>
    <li><a href="#license">License</a></li>
    <li><a href="#contact">Contact</a></li>
    <li><a href="#acknowledgments">Acknowledgments</a></li>
  </ol>
</details>

## About The Project

> **You need the `claude` command** (Claude Code in the terminal), logged in. The Claude desktop app
> alone does not install it. One pasted command then installs everything else:
> see [Getting Started](#getting-started).

You describe a product idea and who it is for. The tool draws a set of **Synthetic customers**
(AI-played personas, built from a **Customer mix** of ages, genders, incomes and regions that you
confirm), asks each one, in its own separate AI call, whether they would buy it, and scores
each answer on a 1–5 **Purchase intent** scale by meaning. It then writes a one-page report: a
ranking of your **Concepts**, who wants them (by age and income), the main reasons to buy and
objections in the customers' own words, and the limits of what you just learned.

The scoring is *semantic similarity rating* (SSR), from the paper
[*LLMs Reproduce Human Purchase Intent via Semantic Similarity Elicitation of Likert Ratings*](https://arxiv.org/abs/2510.08338)
(PyMC Labs and Colgate-Palmolive). Instead of asking a model for a number, which gives flat,
unrealistic ratings, the customer answers in free text and the answer is compared by meaning
with reference statements for each rating.

The project is two parts that work together:

- a **command-line tool** (`synthetic-customers`, written in Rust) that runs the survey and
  writes the report;
- a **skill** for Claude Code (`skills/synthetic-customers/`) that lets you do all of it in plain
  words: describe the idea, confirm the Customer mix, and read the report back. It is written for
  Codex too, but that is [not tested yet](#what-this-is-and-isnt).

### What this is, and isn't

- **It is a way to compare ideas early**: two versions of a product, two prices, two names, two
  wordings. The score means most as a comparison between Concepts, not on its own.
- **It is not a forecast.** Purchase intent is what the AI-played customers say they would do.
  Stated intent is not sales, and the report is not a market size, a validation or a guarantee.
- **It is not a replacement for research with real people.** The paper itself says so. Use it to
  decide what is worth testing with real customers.
- **It works for everyday products the AI knows well** (snacks, toothpaste, household goods). For
  an idea unlike anything in the model's training data, such as a new category or a niche
  technical product, the customers are guessing and the result means little.
- **Results by gender and region are not reported.** They shape who the Synthetic customers are, but the
  paper found the method doesn't reproduce real differences by gender or region, so the report
  breaks results down by age and income only.
- **It works in English.** The default Scorer compares each answer with reference sentences written
  in English, so describe your idea in English.
- **Codex and Cowork are not tested yet.** The tool and the skill are written for Codex too, but no
  survey with Codex has ever been completed. Use Claude Code for now.

### Built With

- [Rust](https://www.rust-lang.org/) with [clap](https://github.com/clap-rs/clap) for the command line
- [tract](https://github.com/sonos/tract), a pure-Rust ONNX runtime, with Hugging Face
  [tokenizers](https://github.com/huggingface/tokenizers) and
  [hf-hub](https://github.com/huggingface/hf-hub), to run the local Scorer
- [bge-small-en-v1.5](https://huggingface.co/BAAI/bge-small-en-v1.5) (BAAI, MIT licence), the
  local Scorer's embedding model
- `claude -p` (Claude Code) to play the customers, or `codex exec` (Codex, not tested yet)

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## Getting Started

### Prerequisites

- **The `claude` command**, logged in. This is Claude Code in the terminal, and the Claude desktop
  app alone does not install it. Get it with the
  [one-line installer](https://code.claude.com/docs/en/setup), then run `claude` once to log in.
  Every Synthetic customer is one call made through your own Claude subscription, and counts
  against its usage limit.
- **No `ANTHROPIC_API_KEY` in your terminal**, unless you want to pay for the calls that way. If it
  is set, Claude Code bills that key for every call instead of your subscription. To use the
  subscription, run `unset ANTHROPIC_API_KEY` first (in PowerShell,
  `Remove-Item Env:ANTHROPIC_API_KEY`).
- About 130 MB of disk for the local Scorer's model, downloaded once.
- **No API key needed.** The default Scorer runs on your computer, needs no account or key, and works
  offline once its model is downloaded. Two optional hosted Scorers (OpenAI, Voyage AI) use your
  own key, set as an environment variable; see [docs/scorer.md](docs/scorer.md).
- Rust is only needed if you build from source.

### Installation

One pasted command installs both parts, the command-line tool and the skill for Claude Code. It needs
no git, no sudo and no administrator rights. Paste it again later to update.

On macOS or Linux, in the Terminal:

```bash
curl -fsSL https://raw.githubusercontent.com/edouard38000/synthetic-customers/main/install.sh | sh
```

On Windows, in PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://raw.githubusercontent.com/edouard38000/synthetic-customers/main/install.ps1 | iex"
```

The script checks the download, starts the tool once to be sure that it runs on your computer, and
says what it put where. If you had changed the skill, your copy is kept and the script says where.
Then:

1. If the script says that a folder is not on your PATH (the list of folders your terminal looks for
   commands in), paste the line it shows and open a new terminal window.
2. If Claude Code is open, restart it so that it finds the skill.
3. [Describe your idea](#with-the-skill). The first time, the skill also downloads the local Scorer's
   model.

[docs/install.md](docs/install.md) shows how to install by hand, pick a version or a folder, or build
from source (Linux on ARM and Alpine Linux need that).

### If a command is not found

- **`claude`**: Claude Code is not installed for the terminal, or its folder is not on your PATH. Run
  its [one-line installer](https://code.claude.com/docs/en/setup). If that doesn't help, see
  [Claude Code's own fix](https://code.claude.com/docs/en/troubleshoot-install#command-not-found-claude-after-installation).
- **`synthetic-customers`**: open a new terminal window first. If it is still not found, paste the
  install command again: it shows the exact line that adds the folder to your PATH.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## Usage

### With the skill

In Claude Code, describe the idea in plain words and in English, for example:

> Would parents in the US buy an oat bar for kids at $4.99, or does $3.99 sell better?

The skill then:

1. **Describes the idea.** It writes each Concept as a short product description (it asks only
   for what it can't assume) and recommends at least two Concepts, or one against a known
   baseline.
2. **Confirms the Customer mix.** It proposes ages, genders, incomes and regions with shares for
   your audience, shows the whole plan (Concepts, Customer mix, number of customers, estimated
   time, limits) and **waits for your yes**. Nothing runs before you confirm.
3. **Runs.** It writes the run file and runs the tool, 200 Synthetic customers per Concept by
   default.
4. **Reads the report back**: the ranking (and whether two Concepts are too close to call),
   who wants it by age and income, reasons and objections in the customers' own words, and the
   limits.

### With the command line

The skill writes a run file for you. You can also write one yourself; the fields are listed in
[the run-file reference](skills/synthetic-customers/reference/run-file.md). Before the first run,
`synthetic-customers setup` downloads the local Scorer's model once.

```toml
# oat-bar.toml
customers_per_concept = 200
respondent = "claude"   # or "codex", not tested yet
model = "haiku"         # haiku, sonnet or opus; Claude only
concurrency = 8
scorer = "local"

[[concepts]]
name = "Oat bar"
text = "A soft oat bar for kids, made with oats and honey. Sold in packs of 6 for $4.99."

[[concepts]]
name = "Oat bar, $3.99"
text = "A soft oat bar for kids, made with oats and honey. Sold in packs of 6 for $3.99."

[customer_mix.age]
"18-34" = 0.40
"35-54" = 0.35
"55+" = 0.25

[customer_mix.income]
"low" = 0.30
"middle" = 0.45
"high" = 0.25
```

```bash
synthetic-customers run oat-bar.toml --html
```

This writes `oat-bar-results/` next to the run file, with `report.md`, `report.html` (one
self-contained page with charts), `answers.jsonl` (every answer and its score), `run.toml` and
`run-state.json`. The commands:

| Command | What it does |
|---|---|
| `synthetic-customers setup` | Checks that `claude` or `codex` is installed and downloads the local Scorer's model once. |
| `synthetic-customers run <run file>` | Asks every Synthetic customer, scores each answer and writes the report. `--out <folder>` picks the results folder, `--html` also writes `report.html`, `--resume` continues a stopped run and asks only the customers who haven't answered. |
| `synthetic-customers report <results folder>` | Rebuilds the report from saved answers without asking anyone again. `--rescore` scores the answers again first (with `--scorer` to pick another Scorer), `--html` also writes the page. |

If a run is stopped by a usage limit or the network, the tool keeps every answer it received and
writes a report marked as a short sample; `--resume` picks it up later.

### The limits, as the report states them

Every report ends with a Limits section. In short:

- Stated intent is not sales: real shoppers buy less often than they say they will.
- It is best for everyday consumer products the AI knows well. Niche, technical or very new
  products are where the AI knows least.
- A comparison means more than one score alone. Use the ranking of several Concepts, and treat
  "too close to call" as exactly that.
- The paper's numbers came from other models (GPT-4o and Gemini 2.0 Flash played the customers).
- A local Scorer is a different embedding model from the paper's OpenAI one, and gives different
  numbers.

### How well the local Scorer agrees with people

The local Scorer is checked against a gold set of 53 written answers to "How likely are you to
purchase the product?", each with the 1–5 rating a person would give it. On it, the default
model (bge-small-en-v1.5) reaches a **Spearman rank correlation of 0.923** and a **mean absolute
error of 0.801**, at about 7 ms per answer on a laptop CPU. The ranking is right; the spread is
narrower than a person's, because SSR pulls answers towards the middle of the scale, which is why
the report leads with comparisons. The hosted Scorers have not been measured yet. The model
comparison, the gold set and the test that guards these numbers are in
[docs/scorer.md](docs/scorer.md).

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## Roadmap

- [x] Command line: `setup`, `run`, `report`, with resume after a stopped run
- [x] Local Scorer that needs no key, checked against a gold set
- [x] OpenAI and Voyage AI Scorers, with keys from environment variables only
- [x] Report with ranking, age and income breakdowns, quotes, limits and an HTML page
- [x] Skill for Claude Code
- [x] Prebuilt binaries for macOS, Linux x86_64 and Windows x86_64, and one command that installs the
      tool and the skill
- [ ] Measure the hosted Scorers against the gold set
- [ ] Prebuilt binaries for Linux on ARM and musl Linux
- [ ] Complete a survey with Codex, and test the skill in Codex and Cowork

See the [open issues](https://github.com/edouard38000/synthetic-customers/issues) for the full
list of proposed features and known problems.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## Contributing

Contributions are welcome. If you have a suggestion that would make this better, fork the repo
and create a pull request, or open an issue.

1. Fork the project
2. Create your feature branch (`git checkout -b feature/my-feature`)
3. Commit your changes
4. Push to the branch (`git push origin feature/my-feature`)
5. Open a pull request

### Top contributors

<a href="https://github.com/edouard38000/synthetic-customers/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=edouard38000/synthetic-customers" alt="Contributors" />
</a>

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## License

Distributed under the Apache License 2.0. See [`LICENSE`](LICENSE) for more information.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## Contact

Edouard — [github.com/edouard38000](https://github.com/edouard38000)

Project link: [https://github.com/edouard38000/synthetic-customers](https://github.com/edouard38000/synthetic-customers)

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## Acknowledgments

- *LLMs Reproduce Human Purchase Intent via Semantic Similarity Elicitation of Likert Ratings*,
  PyMC Labs and Colgate-Palmolive, [arXiv 2510.08338](https://arxiv.org/abs/2510.08338): the
  method this tool implements.
- [semantic-similarity-rating](https://github.com/pymc-labs/semantic-similarity-rating) by
  PyMC Labs (Apache-2.0): the reference code for semantic similarity rating.
- [BAAI](https://huggingface.co/BAAI/bge-small-en-v1.5) for bge-small-en-v1.5, and
  [tract](https://github.com/sonos/tract) for the ONNX runtime.
- [Best-README-Template](https://github.com/othneildrew/Best-README-Template) by Othneil Drew
  (Unlicense), the structure of this README.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

<!-- MARKDOWN LINKS & IMAGES -->
[contributors-shield]: https://img.shields.io/github/contributors/edouard38000/synthetic-customers.svg?style=for-the-badge
[contributors-url]: https://github.com/edouard38000/synthetic-customers/graphs/contributors
[forks-shield]: https://img.shields.io/github/forks/edouard38000/synthetic-customers.svg?style=for-the-badge
[forks-url]: https://github.com/edouard38000/synthetic-customers/network/members
[stars-shield]: https://img.shields.io/github/stars/edouard38000/synthetic-customers.svg?style=for-the-badge
[stars-url]: https://github.com/edouard38000/synthetic-customers/stargazers
[issues-shield]: https://img.shields.io/github/issues/edouard38000/synthetic-customers.svg?style=for-the-badge
[issues-url]: https://github.com/edouard38000/synthetic-customers/issues
[license-shield]: https://img.shields.io/github/license/edouard38000/synthetic-customers.svg?style=for-the-badge
[license-url]: https://github.com/edouard38000/synthetic-customers/blob/main/LICENSE
