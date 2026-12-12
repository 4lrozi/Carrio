# Carrio

An ultra-lightweight, macOS Spotlight–style launcher for Windows built in pure Rust + native Win32 (`windows` crate + GDI). Zero WebView2, zero Electron, zero OpenGL/WGPU.

## Hotkeys & Navigation

- **`Alt + Space`** — Toggle the floating search bar (centered ~23% from the top of the active monitor)
- **`Up` / `Down`** — Move selection through results
- **`Enter`** — Execute selected result (launch app, copy calculation, open path/URL, run command, or search web)
- **`Esc`** or click outside — Dismiss search bar
- **`Ctrl + Backspace`** — Delete previous word
- **Mouse** — Hover to highlight, click any row to run

## Features

### 1. Instant All-Drives App, Game & File Search
Carrio caches apps (`apps.tsv`) and files/folders (`files.tsv`) next to `carrio.exe` for instant startup and ultra-low RAM:
- **Start Menu:** `%APPDATA%\Microsoft\Windows\Start Menu\Programs` & `C:\ProgramData\Microsoft\Windows\Start Menu\Programs` (`.lnk`, `.url`)
- **Desktop:** User Desktop, OneDrive Desktop, & Public Desktop (`.lnk`, `.url`, `.exe`)
- **Microsoft Store / UWP / System Apps:** `shell:AppsFolder`
- **Steam Games:** Installed games detected via Steam `libraryfolders.vdf` & `appmanifest_*.acf`
- **Windows Registered Apps:** `HKCU` & `HKLM` `App Paths` registry keys
- **All Drives Executables:** Auto-scans `C:\Program Files`, `C:\Program Files (x86)`, `%LOCALAPPDATA%\Programs`, `Downloads`, `Documents`, and all fixed drives (`D:\`, etc.) for `.exe`/`.lnk`/`.url`
- **Full File & Folder Search:** Indexes files and folders across `C:\Users\{Desktop,Documents,Downloads,Pictures,Videos,Music}` and non-system fixed drives (`D:\`, etc.) — type any query (2+ chars) or **`f <query>`** to search files/folders only
- **Custom Folders (`folders.txt`):** Click **Custom Folders (`folders.txt`)** in the tray menu to add any extra paths, then click **Re-index Apps & Files**.

Ranks exact, prefix, word-boundary, substring, and fuzzy subsequence matches. Use **Re-index Apps & Files** from the tray menu after adding new apps or files.

### 2. Live Calculator & Unit Converter
Press **`Enter`** on any result to copy it to the Windows clipboard.

- **Math expressions:** `+`, `-`, `*`, `/`, `^`, `%` (modulo or percentage), parentheses `(...)`, `sqrt(...)`, `abs(...)`, `pi`
  - Examples: `25 * 4 + 10%` (`110`), `200 - 15%` (`170`), `50% * 200` (`100`), `sqrt(144) + pi`, `10 % 3`
- **Unit conversions** (`<value> <from> to|in <to>`):
  - **Length:** `mm`, `cm`, `m`, `km`, `in`, `ft`, `yd`, `mi` (e.g. `10 km to mi`)
  - **Weight:** `g`, `kg`, `oz`, `lb` (e.g. `150 lb in kg`)
  - **Temperature:** `c`, `f`, `k` (e.g. `100 f to c`, `-40c in f`)
  - **Data (1024-based):** `b`, `kb`, `mb`, `gb`, `tb` (e.g. `2 gb to mb`)

### 3. Quick System Commands
Type the exact command or prefix with `>` (type `>` alone to list non-destructive commands):
- `lock` — Lock workstation
- `sleep` — Put PC to sleep
- `settings` — Open Windows Settings (`ms-settings:`)
- `cmd` — Open Command Prompt
- `powershell` — Open Windows PowerShell
- `taskmgr` — Open Task Manager
- `empty bin` — Empty Recycle Bin (with standard Windows confirmation)
- `>restart` / `restart` — Restart PC immediately (exact match required)
- `>shutdown` / `shutdown` — Shut down PC immediately (exact match required)

### 4. Direct Paths, URLs & Web Search
- **Paths:** `C:\Users`, `D:\Carrio`, `\\server\share` → opens in Explorer
- **URLs:** `https://rust-lang.org`, `github.com` → opens in default browser
- **Web search:** `g <query>` or fallback **Search Google for "..."** at the bottom of any query

## Install & Auto-Start on Windows Login

Run **`install.bat`** (or `carrio.exe --install`) — no Administrator privileges required:
- Installs `carrio.exe` to `%LOCALAPPDATA%\Programs\Carrio\carrio.exe`
- Adds a **Carrio** shortcut to your Start Menu
- Enables **Start with Windows** (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Carrio`)
- Registers **Carrio** in **Windows Settings → Apps → Installed apps**
- Launches Carrio right away

Optional CLI flags: `--quiet` / `-q` (no confirmation popup), `--no-launch` (install without starting immediately).

### Updating an Existing Installation
- **From source (`D:\Carrio`):** Run **`install.bat`** — it rebuilds `target\release\carrio.exe`, closes the running instance gracefully, replaces `%LOCALAPPDATA%\Programs\Carrio\carrio.exe` (keeping your `folders.txt`), refreshes the Start Menu shortcut/icon, and relaunches Carrio.
- **From a standalone binary:** Run `carrio.exe --update` (or `carrio.exe --install`).

## System Tray & Uninstall

Right-click the tray icon for:
- **Open (`Alt + Space`)**
- **Re-index Apps & Files**
- **Custom Folders (`folders.txt`)**
- **Start with Windows** — toggles `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Carrio` (no admin required)
- **Exit**

### Uninstall
Use **Windows Settings → Apps → Carrio → Uninstall**, run **`uninstall.bat`**, or run:
```text
carrio.exe --uninstall
```
