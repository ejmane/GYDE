//! Generates a sample guide with fake data, without calling an AI.
//!
//!   cargo run --example sample_guide
//!
//! Open the printed index.html in a browser to check the UI.

use rebuild::config::Config;
use rebuild::guide::write_guide;
use rebuild::pipeline::{
    Analysis, Architecture, GeneratedStep, GlossaryEntry, QuizItem, StepContent, StepSpec,
};
use rebuild::scan::{ExcludedFile, FileDoc, RedactedFile, ScanReport};
use std::path::Path;

fn main() -> anyhow::Result<()> {
    let out = std::env::temp_dir().join("rebuild-sample-guide");

    let scan = ScanReport {
        root: "/home/you/projects/tiny-notes".into(),
        files: vec![
            FileDoc {
                rel_path: "src/main.rs".into(),
                chars: 420,
                text: "fn main() {}\n".repeat(30),
            },
            FileDoc {
                rel_path: "src/db.rs".into(),
                chars: 220,
                text: "pub fn connect() {}\n".repeat(10),
            },
            FileDoc {
                rel_path: ".env".into(),
                chars: 60,
                text: "DATABASE_URL=<redacted>\nPORT=8080\n".into(),
            },
        ],
        excluded: vec![ExcludedFile {
            path: "id_rsa".into(),
            reason: "private key".into(),
        }],
        redacted: vec![RedactedFile {
            path: ".env".into(),
            counts: [("env value".to_string(), 1)].into_iter().collect(),
        }],
        total_chars: 700,
    };

    let analysis = Analysis {
        architecture: Architecture {
            app_name: "Tiny Notes".into(),
            one_liner: "A tiny note-taking web app".into(),
            tech_stack: vec!["Rust".into(), "Axum".into(), "SQLite".into()],
            overview_md: "Tiny Notes lets you create, edit and delete notes.\n\n- **Create** a note\n- **List** notes\n- **Delete** a note".into(),
            architecture_md: "```\nsrc/\n  main.rs    HTTP server and routes\n  db.rs      SQLite access\n```\n\nRequests flow from `main.rs` into `db.rs`.".into(),
        },
        steps: vec![
            GeneratedStep {
                spec: StepSpec {
                    id: "01".into(),
                    title: "Set up the Rust project".into(),
                    phase: "Setup".into(),
                    goal: "Install the toolchain and create the project skeleton.".into(),
                    files: vec!["Cargo.toml".into()],
                    concepts: vec!["cargo".into()],
                },
                content: StepContent {
                    goal_md: "By the end of this step you have a Rust project that compiles and prints a greeting.".into(),
                    concepts_md: "`cargo` is Rust's build tool and package manager.\n\n```bash\ncargo --version\n```".into(),
                    setup_md: "```bash\ncurl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh\ncargo new tiny-notes\ncd tiny-notes\n```".into(),
                    code_md: "In `src/main.rs`:\n\n```rust\nfn main() {\n    println!(\"Tiny Notes\");\n}\n```\n\nRun it with `cargo run`.".into(),
                    checkpoint_md: "`cargo run` prints `Tiny Notes`.".into(),
                    pitfalls_md: "- `cargo: command not found` → restart your shell after installing rustup.".into(),
                    quiz: vec![QuizItem {
                        question: "What does `cargo new` create?".into(),
                        answer_md: "A new Rust package: `Cargo.toml`, `src/main.rs` and a git repository.".into(),
                    }],
                },
            },
            GeneratedStep {
                spec: StepSpec {
                    id: "02".into(),
                    title: "Add a SQLite database".into(),
                    phase: "Data".into(),
                    goal: "Store notes in SQLite.".into(),
                    files: vec!["src/db.rs".into()],
                    concepts: vec!["SQL".into(), "migrations".into()],
                },
                content: StepContent {
                    goal_md: "We add a small database layer.".into(),
                    concepts_md: "A table is a typed list of rows.".into(),
                    setup_md: "```bash\ncargo add rusqlite\n```".into(),
                    code_md: "```rust\npub fn connect() -> rusqlite::Connection {\n    rusqlite::Connection::open(\"notes.db\").unwrap()\n}\n```".into(),
                    checkpoint_md: "`notes.db` is created when you run the app.".into(),
                    pitfalls_md: "- Remember to add the dependency to `Cargo.toml`.".into(),
                    quiz: vec![QuizItem {
                        question: "Why is a database better than a text file here?".into(),
                        answer_md: "Concurrent edits, queries and typed rows come for free instead of being reimplemented by hand.".into(),
                    }],
                },
            },
        ],
        glossary: vec![
            GlossaryEntry {
                term: "Cargo".into(),
                definition_md: "Rust's build tool and package manager. `cargo run` compiles and starts the app.".into(),
            },
            GlossaryEntry {
                term: "Migration".into(),
                definition_md: "A versioned change to the database schema, applied once and recorded.".into(),
            },
        ],
    };

    let index = write_guide(
        &out,
        Path::new("/home/you/projects/tiny-notes"),
        "demo-model",
        &analysis,
        &scan,
        &Config::default(),
    )?;
    println!("Wrote {}", index.display());
    Ok(())
}
