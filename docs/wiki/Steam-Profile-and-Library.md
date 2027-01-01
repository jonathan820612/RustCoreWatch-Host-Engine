# 🎲 Steam Profile & Library

![Gaming Library (Multi-Store)](https://raw.githubusercontent.com/jonathan820612/RustCoreWatch-Host-Engine/main/images/showcase/gaming-library.png)

**Location:** `🎮 Gaming ▾ → Steam Profile & Library` (`#tabSteamProfile`)

Inspect your Steam account (or look up any public Steam profile), compare owned vs. locally installed games, launch or install games in one click, and let **Game Roulette** pick what to play next.

---

## Local Detection vs. Steam Web API Key

1. **Zero-Config Local Detection**: Automatically reads `HKCU\Software\Valve\Steam`, `config\loginusers.vdf`, `steamapps\libraryfolders.vdf`, `appmanifest_*.acf`, and `userdata\<id>\config\localconfig.vdf` across all drives to show installed games, disk footprint, queued updates, and local playtime.
2. **Complete Owned Library (Optional Free API Key)**: Valve gates `/games?tab=all` behind Sign-In on web profiles. Click **🔑 API Key → 🌐 Get Free Steam API Key** (`steamcommunity.com/dev/apikey`) and paste your key once—it is encrypted at rest using **Windows DPAPI** (`CryptProtectData`).

---

## Key Features

- **Account Lookup & Bookmarks**: Search by **SteamID64**, **Vanity ID**, or **Profile URL**, and switch between local Steam accounts or saved bookmarks with 1 click.
- **Library Metrics**: Owned Games, Installed vs. Not Installed counts, Total Installed Size (GB), Total Playtime, Last 2 Weeks, Unplayed Backlog %, and Stale Installed Games (>6 months).
- **🎲 Game Roulette**: Filter by **All Owned**, **Installed**, **Not Installed**, or **Unplayed (0h)**, spin the animated reel, and immediately **▶ Play Now** (`steam://rungameid/<appid>`) or **⬇️ Install via Steam** (`steam://install/<appid>`).
- **Complete Library Table**: Search, filter, sort, **▶ Play**, **⬇️ Install**, **✓ Verify Files**, **📂 Open Install Folder**, **🗑 Uninstall**, and **🛒 Store Page**.
