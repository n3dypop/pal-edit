<p align="center">
  <img src="icon/pal-edit.svg" width="112" alt="Pal Edit icon">
</p>

<h1 align="center">Pal Edit</h1>

<p align="center">
  An unofficial Windows tool to edit Palworld saves and look up the game's data.
</p>

![The Palbox and the Pal editor](docs/images/pals.png)

## Features

- **Edit Pals**: see the Pals in your party, Palbox, bases, Dimensional Pal Storage and Global Palbox in the same order as the game. Change their level, IVs, passives, skills, condition and more.
- **Create, copy and move Pals**: create new Pals from the Paldeck, duplicate them, or move and swap them between storages. Many Pals can be handled at once.
- **Edit the player**: change the inventory, equipment, stats, skills, technology and appearance on screens laid out like the game's menus.
- **Edit the world**: change bases, guilds, research, expeditions, quests, world settings and more.
- **Game guide**: look up Pals, items, active skills, passives, technology and buildings. Includes a breeding simulator and a damage calculator.
- **Automatic backups**: the save is always zipped before it is overwritten, and can be restored from the start screen.
- **17 languages**: the same languages as Palworld.
- **Keyboard and screen reader friendly**: every control has a name for screen readers and can be reached with the keyboard alone.

| Player | Game guide |
|---|---|
| ![The player's inventory, equipment and stats](docs/images/player.png) | ![A Pal in the game guide](docs/images/guide.png) |
| **Technology** | **Breeding simulator** |
| ![Unlocking technology](docs/images/technology.png) | ![The breeding simulator](docs/images/breeding.png) |

![The element matchup chart](docs/images/matchup.png)

## Requirements

- Windows 10 or 11 (64-bit)
- Palworld for Steam, version **1.1.0.106683**, installed on the same PC

Pal portraits, item icons, names and numbers are read from your own Palworld installation. Pal Edit does not include any game data or images. Other versions of Palworld can be opened too, but Pal Edit warns you before it reads them.

## Download

Open **Actions** in this repository, choose the latest successful **Build** run, and download `pal-edit-windows-x64` under **Artifacts**. Unzip it and run `pal-edit.exe`. No installation is needed.

## Getting started

1. **Quit Palworld.** If the game is running, it may overwrite the save when it saves on its own.
2. Start `pal-edit.exe`. Pal Edit finds Palworld through Steam. If it cannot, choose `steamapps\common\Palworld` under **Settings** → **Game folder**.
3. The first start takes a little longer while Pal Edit reads the Pal art and names from the game. Later starts are quick.
4. Choose **Open save** and pick `Level.sav`. It is usually here:

   ```text
   %LOCALAPPDATA%\Pal\Saved\SaveGames\<Steam ID>\<world ID>\Level.sav
   ```

5. Select a Pal or the player and edit. Edits are not written right away; they wait in **Pending changes**.
6. Review and apply them with the check mark button at the top right, then choose **Save** (`Ctrl`+`S`) to write them to the save.

You can also use the game guide without opening a save (`Ctrl`+`G`).

## Staying safe

- Before every save, Pal Edit zips the original files as a backup. **Settings** → **File locations** shows where they go.
- If in doubt, copy the whole save folder before you try anything.
- **Standard mode** (the default) checks your edits for combinations the game cannot produce, such as skills a Pal cannot learn or passives that cannot be combined. **Extended mode** lifts some of these limits and is turned on in **Settings**.
- Loading and re-saving in the game has not been tested for every kind of edit. Always keep a backup of worlds you care about.
- To edit a dedicated server's save, stop the server first.

## User guide

The [user guide](docs/MANUAL.md) explains every screen in detail.

## Building from source

You need Rust 1.100.1 (MSVC) and the Visual Studio C++ build tools with the Windows SDK.

```powershell
cargo +1.100.1 build --release --locked
.\target\release\pal-edit.exe
```

GitHub Actions builds and tests the same way on every push (`.github/workflows/build.yml`).

## Disclaimer

Pal Edit is an unofficial, personal project and is not affiliated with Pocketpair, Inc. Palworld and its names and images belong to Pocketpair, Inc. Use Pal Edit at your own risk; the author is not responsible for any loss or damage.

## Credits

- The UI uses [Geist Sans and Geist Mono](https://vercel.com/font) ([SIL Open Font License 1.1](fonts/LICENSE.txt)).
- The app icon and the symbols for actions the game has no symbol for were drawn for Pal Edit.
