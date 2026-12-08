# Lull

Lull is a lightweight Windows browser that ports Office Commun's Search
(Mac, MIT licensed) and is tuned for low RAM. PLAN.md in this folder is the
source of truth for stack, features, RAM strategy and milestones. Read it first.

## Rules

- Rust + webview2-com + windows crate. Crate name `lull-browser`, binary `lull.exe`.
- Never use the name "Search" or Search's icon in anything user facing. Keep
  Search's MIT notice in `LICENSE-Search` for anything taken from its code.
- Default search engine is Google, switchable in settings.
- Work one milestone at a time, starting with Milestone 0. For each one: build,
  run it so the user can see it, check memory use, then commit and tag before
  moving on.
- Ask the user before any big design change from PLAN.md.

## First session

1. Check the setup from "Setup on the laptop" in PLAN.md (rustup, the
   aarch64-pc-windows-msvc target, MSVC build tools with the Windows SDK,
   WebView2 runtime, git) and tell the user what is missing.
2. Run `git init` here and help the user push to a new GitHub repo called `lull`.
3. Do Milestone 0: a Rust window that opens one WebView2 tab at google.com.
