# Git Commit & CI Hygiene

Prevents broken pushes to `main` when multiple tasks or agents share a dirty working tree.

## When this applies

- Staging, committing, or pushing any change in `panel`, especially when `git status` shows unrelated modified or untracked files.

## Rules

- **CRITICAL**: NEVER commit a modified file that imports or references an untracked class, service, route, migration, or `.agents/rules/*.md` file without staging every referenced file in the same commit.
- **CRITICAL**: ALWAYS inspect `git status --porcelain` and `git diff --cached` before committing — NEVER sweep unrelated WIP hunks into a commit or leave half of a feature unstaged.
- **CRITICAL**: ALWAYS keep `AGENTS.md` `## Rules` in exact 1:1 sync with committed `.agents/rules/*.md` files; NEVER stage an `AGENTS.md` index bullet whose target rule file is untracked.
- **ALWAYS** run `vendor/bin/pint --format agent` on modified PHP files and verify the affected Pest test suite (`php artisan test --compact`) passes before committing.
- **ALWAYS** verify that every newly added `use App\...` symbol in `git diff --cached` exists in the staged/HEAD tree, and check the resulting GitHub Actions `ci` run after pushing.
