# Laravel for Rust Application

This is a full-stack Laravel for Rust application with an Inertia + React + TypeScript + Tailwind frontend.

Project guidance lives in Cursor Rules under `.cursor/rules/`. Start with `cursor-rules-index.mdc`, which indexes every rule and when to read it. This file and the skills under `.agents/skills/` are thin entry points for agents that only read `AGENTS.md` or skills: they point at the rules and do not repeat them.

| Area | Rule | Stub |
| --- | --- | --- |
| Project layout, commands, conventions | `.cursor/rules/laravel-rust-app.mdc` | this file |
| Framework docs lookup, code philosophy, handlers | `.cursor/rules/laravel-rust-backend.mdc` | `.agents/skills/writing-laravel-rust-apps/SKILL.md` |
| Models, queries, migrations, factories | `.cursor/rules/models-and-database.mdc` | `.agents/skills/database-and-models/SKILL.md` |
| Validation and typed input | `.cursor/rules/validation-and-input.mdc` | `.agents/skills/validation-and-input/SKILL.md` |
| Authentication and authorization | `.cursor/rules/auth-and-authorization.mdc` | `.agents/skills/auth-and-authorization/SKILL.md` |
| Jobs, workflows, events, scheduling | `.cursor/rules/queues-and-workflows.mdc` | `.agents/skills/queues-and-workflows/SKILL.md` |
| Testing | `.cursor/rules/testing.mdc` | `.agents/skills/testing-laravel-rust-apps/SKILL.md` |
| Inertia frontend | `.cursor/rules/inertia-frontend.mdc` | `.agents/skills/inertia-frontend/SKILL.md` |
| Upgrading laravel-rust | `.cursor/rules/upgrading-laravel-rust.mdc` | `.agents/skills/upgrading-laravel-rust/SKILL.md` |
| Writing and indexing rules | `.cursor/rules/cursor-rules-conventions.mdc` | n/a |

## Commands

- Run tests: `cargo test`
- Lint / format Rust: `cargo clippy --all-targets` / `cargo fmt`
- Typecheck / lint frontend: `npm run types:check` / `npm run check`
- App commands: `laravel <command>` (or `cargo run -- <command>`)

## Skills

`.agents/skills/` holds pointer stubs only. The authoritative content is in `.cursor/rules/`; read the matching rule (or this file) instead of relying on a skill body. When guidance changes, edit the rule and leave the stub alone.
