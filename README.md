# Lull

A small, quiet browser for Windows, built to use as little memory as it can.

![Lull's icon](assets/lull.png)

Lull is written in Rust on Microsoft Edge WebView2, which is already part of
Windows. A typical session with a few tabs uses around 225 MB, all
processes counted. Tabs you aren't using go to sleep, and tabs you haven't
opened yet don't load.

## What it does

- **Tabs that sleep**: in a sidebar or along the top. Pins, folders, tab
  groups, and up to four pages side by side.
- **Spaces**: separate sets of tabs, each with its own colour. A space can
  also keep its own sign-ins. Profiles keep everything apart, and private
  tabs keep nothing.
- **Shield**: blocks ads and trackers built in, including YouTube ads. You
  can add your own filter lists and rules.
- **Bookmarks, history and passwords**. Passwords are kept in Windows'
  Credential Manager. Windows Hello is asked for before one is shown.
- **Import** from Chrome, Edge, Brave, Vivaldi, Opera, Arc and Firefox:
  bookmarks, history and passwords.
- **Sync** through any folder, for example OneDrive or Dropbox.
- **Extensions** from the Chrome Web Store, Edge Add-ons and Firefox
  Add-ons. Firefox add-ons are converted, and each extension gets a short
  report on what works.
- **Floating video** in its own small window.
- **Quiet updates** that start the next time Lull opens.

## Install

Download `lull-setup-x64.exe` from
[Releases](https://github.com/amarnathprusti20-sudo/lull/releases) and run
it. It installs for your account only and needs no admin rights. The
installer isn't code-signed yet, so Windows SmartScreen may warn you the
first time: choose **More info › Run anyway**.

To make Lull your default browser, go to **Settings › About Lull › Make Lull
the Default**.

Windows 10 or 11 (x64) is required. ARM64 builds are planned.

## Build it yourself

You need Rust (stable, MSVC) and the Windows SDK.

```powershell
cargo build --release
```

That gives you `target\release\lull.exe`. To make the installer, use
[Inno Setup 6](https://jrsoftware.org/isinfo.php):

```powershell
iscc installer\lull.iss
```

## Licence

Lull is MIT licensed: see [LICENSE](LICENSE). Parts of Lull are ported from
Office Commun's Search, which is also MIT; its notice is in
[LICENSE-Search](LICENSE-Search). Libraries Lull uses are listed in
[THIRD-PARTY.md](THIRD-PARTY.md).
