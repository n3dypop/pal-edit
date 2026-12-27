<p align="center">
  <img src="icon/pal-edit.svg" width="112" alt="Pal Edit icon">
</p>

<h1 align="center">Pal Edit</h1>

<p align="center">
  An unofficial Windows tool to edit Palworld saves and look up the game's data.
</p>

![The Palbox and the Pal editor](docs/images/pals.png)

## Features

Press **Ctrl+K** in an open save for [save health, selective restore, batch editing and planning](docs/MANUAL.md#commands-and-workspace). Close the game and server before writing a save.

- **Edit Pals**: see the Pals in your party, Palbox, bases, Dimensional Pal Storage and Global Palbox in the same order as the game. Change their level, IVs, passives, skills, condition and more.
- **Create, copy and move Pals**: create new Pals from the Paldeck, duplicate them, or move and swap them between storages. Many Pals can be handled at once.
- **Edit the player**: change the inventory, equipment, stats, skills, technology and appearance on screens laid out like the game's menus.
- **Edit the world**: change bases, guilds, research, expeditions, quests, world settings and more.
- **Game guide**: look up Pals, items, active skills, passives, technology and buildings. Includes a breeding simulator and a damage calculator.
- **Automatic backups**: the save is always zipped before it is overwritten, and can be restored from the start screen.
- **17 display languages** are available. Some newer messages fall back to English, and some game data or diagnostic text may appear in Japanese.
- **Text size** adjusts to the window. Choose a fixed size from 90% to 120% in **Editor settings** → **General**.
- **Keyboard and screen reader support** includes navigation shortcuts, control names and status updates.

| Player | Game guide |
|---|---|
| ![The player's inventory, equipment and stats](docs/images/player.png) | ![A Pal in the game guide](docs/images/guide.png) |
| **Technology** | **Breeding simulator** |
| ![Unlocking technology](docs/images/technology.png) | ![The breeding simulator](docs/images/breeding.png) |

![The element matchup chart](docs/images/matchup.png)

## Requirements

- Windows 10 or 11 (64-bit)
- Palworld for Steam, version **1.1.1.106792**, installed on the same PC

Pal portraits, item icons, names and numbers are read from your own Palworld installation. The executable contains no extracted game data or artwork. Other versions of Palworld can be opened too, but Pal Edit warns you before it reads them.

## Download

Download [pal-edit-windows-x64.zip](https://github.com/n3dypop/pal-edit/releases/latest/download/pal-edit-windows-x64.zip) from the [latest release](https://github.com/n3dypop/pal-edit/releases/latest). Extract the ZIP and run `pal-edit.exe`. No installation is needed.

## Getting started

1. **Quit Palworld.** If the game is running, it may overwrite the save when it saves on its own.
2. Start `pal-edit.exe`. Pal Edit finds Palworld through Steam. If it cannot, choose `steamapps\common\Palworld` under **Editor settings** → **Files** → **Game**, then choose **Save settings**.
3. The first start takes a little longer while Pal Edit reads the Pal art and names from the game. Later starts are quick.
4. Choose **Open save** and pick `Level.sav`. It is usually here:

   ```text
   %LOCALAPPDATA%\Pal\Saved\SaveGames\<Steam ID>\<world ID>\Level.sav
   ```

5. Select a Pal and edit it. Pal edits appear immediately in **Change** (`Ctrl`+`E`).
6. For player or world edits, open **Player and world**. Review **Pending changes**, then select the check mark at the top right (**Check and apply**).
7. Review **Change** and choose **Save over** (`Ctrl`+`S`). The editor backs up the files before writing. To keep the originals untouched, use **Save as** in a separate folder.

You can also use the game guide without opening a save (`Ctrl`+`G`).

## Staying safe

- Before every save, Pal Edit zips the original files as a backup. **Settings** → **File locations** shows where they go.
- If in doubt, copy the whole save folder before you try anything.
- **Standard mode** (the default) checks your edits for combinations the game cannot produce, such as skills a Pal cannot learn or passives that cannot be combined. **Extended mode** lifts some of these limits and can be enabled under **Editor settings** → **General**.
- Loading and re-saving in the game has not been tested for every kind of edit. Always keep a backup of worlds you care about.
- To edit a dedicated server's save, stop the server first.

## User guide

See the [user guide](docs/MANUAL.md) for controls, editing limits and recovery steps. Some screenshots show an earlier layout.

## Building from source

You need Rust 1.100.1 (MSVC), PowerShell 7 and the Visual Studio C++ build tools with the Windows SDK.

```powershell
rustup run 1.100.1 pwsh -NoProfile -File .\scripts\build-release.ps1
.\target\release\pal-edit.exe
```

The release script removes local build paths from Rust diagnostics and checks the executable for those paths. GitHub Actions uses the same script after running the tests.

## Disclaimer

Pal Edit is an unofficial, personal project and is not affiliated with Pocketpair, Inc. Palworld and its names and images belong to Pocketpair, Inc. Use Pal Edit at your own risk. The author is not responsible for any loss or damage.

## Credits

- The UI uses [Geist Sans and Geist Mono](https://vercel.com/font) ([SIL Open Font License 1.1](fonts/LICENSE.txt)) and [M PLUS 1](https://github.com/coz-m/MPLUS_FONTS) for Japanese ([SIL Open Font License 1.1](fonts/MPLUS1-OFL.txt)).
- The app icon and the symbols for actions the game has no symbol for were drawn for Pal Edit.
- The Windows download includes Rust dependency licenses and notices in `THIRD-PARTY-NOTICES.txt`.
