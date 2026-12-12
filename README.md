<p align="center">
  <img src="assets/brand/icon.svg" alt="pard app icon" width="88">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/logo-dark.svg">
    <img src="assets/brand/logo-light.svg" alt="pard" height="72">
  </picture>
</p>

<h3 align="center">less noise. more progress.</h3>

<p align="center">Plan your work. See what needs you next.<br>A keyboard-first GitHub client for developers who work with coding agents.</p>

A desktop client for GitHub Issues, Projects, Pull Requests, Actions and Releases. GitHub is the whole backend; the app keeps only a cache and its own state on disk.

## Current status

pard is under active development. The read engine and the issue list and detail screens are complete; optimistic writes are in progress.

The current app supports:

- GitHub sign-in with the device flow and a local cache.
- An issue list grouped by status, with text, label, priority and cycle filters.
- Issue details with Markdown descriptions, Project fields and comments.
- Keyboard navigation and status and priority changes through an optimistic write queue.

Next in the current milestone: create and edit issues, post comments and write Project changes. See [progress](progress.md) for the latest development status, the [roadmap](docs/roadmap/README.md) for milestones, and [docs/README.md](docs/README.md) for the product and technical documentation.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this project by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
