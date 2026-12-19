# Contributing to neops

Thank you for looking. Bug reports, feedback and small fixes are all welcome.

## Reporting

- **A bug:** open an issue with the *Bug report* form. Say which distribution
  and kernel you use, how you installed neops, and whether you ran it with
  `sudo`.
- **Feedback, questions, ideas:** start a
  [discussion](https://github.com/neops-project/neops/discussions). What you
  expected and did not find is as useful as what broke.
- **Screenshots of the city:** start it with `neops --serve --anonymous`, so
  that user names, addresses and paths are hidden.
- **Security problems:** do not open a public issue. Use *Report a
  vulnerability* under the repository's **Security** tab.

## Building and testing

You need Linux and Rust 1.93 or newer. There is nothing else to install.

```bash
cargo build
cargo test                                  # unit tests, and a comparison with ps
cargo clippy --all-targets -- -D warnings
cargo fmt
```

Where `ps` from procps is installed, `cargo test` compares the output of both
on your machine (`tests/like_ps.rs`). The CI runs the same checks on every pull
request, without that comparison.

To try your change in the city, run `cargo run -- --serve` and open the
printed address.

## How the code is kept

- **The Rust standard library only.** No crates. A new dependency would need a
  very good reason; ask in an issue first.
- **The page has no build step.** It is plain JavaScript modules and CSS in
  `src/serve/assets/`, built into the program. A new script must be listed in
  `FILES` in `src/serve/http.rs`; a test checks this.
- **Nothing from the internet.** The page loads nothing from other hosts, and
  the content security policy forbids inline scripts and styles.
- **Read-only by default.** Only the task manager may change a process, and
  only after asking.
- **Documentation follows the code.** A new option belongs in the man page
  (`man/neops.1`), and a test checks that every option is listed there. The
  README and `docs/GUIDE.md` describe what a user sees.
- **Plain words.** Messages, help text and the tutorial are written for people
  who are not kernel developers.

## Pull requests

- Keep a pull request to one change, and say what it fixes or adds.
- Run `cargo fmt`, `cargo clippy` and `cargo test` before you send it.
- If you change what neops prints, compare it with `ps` where that makes sense.
- Contributions are under the MIT license, like the rest of the project.

<!-- TODO(maintainer): decide on AI-assisted contributions and replace this
     comment, for example: "Code written with an AI assistant is welcome if you
     say so in the pull request and have read and tested every line." -->
