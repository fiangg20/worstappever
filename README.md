# Tayang

A small unofficial YouTube client for Windows, written in Rust. It reads data through YouTube's InnerTube API and plays videos with YouTube's embedded player.

## Build it on GitHub

1. Unzip the file and open the `tayang` folder until you see `Cargo.toml`.
2. Go to github.com/new, type a name, click **Create repository**.
3. Click **uploading an existing file**, drag everything inside the folder into the page, wait, then click **Commit changes**.
4. Open the **Actions** tab and wait for the green check (about 3 to 8 minutes). If nothing starts, click **Build**, then **Run workflow**.
5. Open **Releases** on the repo page, download `Tayang.exe` and double-click it.

Windows may show "Windows protected your PC" because the file is unsigned. Click **More info**, then **Run anyway**.

It needs the Microsoft Edge WebView2 Runtime, which up-to-date Windows 10 and 11 already have.

## What works

Home, search, subscriptions, history, watch later, liked videos, channel videos, the watch page with up next and comments, like, dislike, subscribe, dark and light theme.

Not included: Shorts, live chat, uploading, writing comments, playlists, notifications.

## Signing in

Click **Sign in**. Google's own page opens in a separate window. The app does not read what you type there. After sign-in, the session cookies stay in `%LOCALAPPDATA%\Tayang`, and they are sent only to YouTube. **Sign out** removes them.

This is an unofficial client, which YouTube's terms do not allow. Use a secondary Google account if losing access to your main one would hurt.

## Shortcuts

`/` focuses search. `Alt` + left arrow goes back.
