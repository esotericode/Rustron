# Rustron Next

The menu of the TV emulator box, written new for the graphics chip. It replaces the older TV Console launcher and works with the same games, emulators and preferences.

```sh
cargo run --release -- --demo                    # sample games, changes nothing
cargo run --release -- --roms ~/roms             # your own
tests/check                                      # all checks
packaging/build                                  # an Arch package in dist/
```

Building needs `rust`, `pkgconf` and `sdl3`. Running needs a Vulkan driver and `adwaita-fonts`. After a change in `shaders/`, run `shaders/build` (needs `shaderc`).

## Buttons

| Pad | Keyboard | |
| --- | --- | --- |
| D-pad or stick | Arrows | Browse. Hold to glide, a light push of the stick glides slowly |
| A | Enter | Play |
| Y | Y | Favorite |
| View | / or F | Search all systems |
| Menu | M | Settings |
| LB, RB | PgUp, PgDn | Previous or next letter |
| Right stick | S | A random game |
| X | R | Look for new games |
| LB + RB + View + Menu | | Hold to leave a game |

In the terminal, with the keyboard on screen:

| Pad | |
| --- | --- |
| D-pad or stick, A | Choose a key and type it |
| X, Y, Menu | Delete, Space, Enter |
| LB, RB | Shift for the next key, Tab to complete a name |
| Right stick | Arrow keys. Up is the last command |
| LT, RT | Older and newer lines |
| View | Hide the keyboard. The pad then steers the program: arrows, A for Enter, B for Esc |
| B | Close. What runs goes on, and the terminal is as before when it opens again |

A real keyboard types as usual, and Shift + Esc closes the terminal.

## How it works

| File | |
| --- | --- |
| `app.rs`, `settings.rs`, `search.rs`, `keyboard.rs` | What the menu shows and how it reacts. No drawing, no devices |
| `terminal.rs` | The shell in the menu, and what buttons and keys mean to it |
| `ui/` | What it looks like. Sizes, colors and shared parts are in `ui/mod.rs` |
| `canvas.rs`, `text.rs`, `gpu.rs`, `shaders/` | Shapes and letters, and how the graphics chip draws them |
| `motion.rs` | Springs, and even frame times |
| `shell.rs` | The window and the main loop |
| `input.rs`, `game.rs`, `work.rs`, `sound.rs` | Pads and keys, the running emulator, background work, menu sounds |
| `library.rs`, `host.rs` | Games and preferences, and the system tools. From TV Console |

**Drawing.** A frame is a list of a few hundred shapes and one or two draw calls. Letters are not pictures: the shader gets the curves of the font at a light and a bold weight, and draws any size, position and weight between. So moving text is as sharp as text at rest.

**Time.** While something moves, the loop waits for the screen, reads the newest input, moves everything and draws. Movement goes by the refreshes of the screen, not by the measured time, which always jitters a little. At rest nothing is drawn and the loop sleeps.

**Games.** Before the menu hides for a game, it gives back all its pictures and gets new ones on return. Gamescope keeps the pictures of a hidden window, and version 0.1.0 froze after two games because of that. `tests/gamescope` checks it on the TV, off screen: copy it there and run `sudo -u player -H ./gamescope /usr/bin/rustron-next test 55`.

**PC ports.** A game that was rebuilt as a PC program needs no emulator. Its start script is a file in the folder `ports` next to the other games, and the menu shows it under PC Ports with the name of the file. The system in `13-ports.toml` names no emulator, so the menu starts the file itself. The exit buttons work as in every game: they send SIGTERM to the script and everything it started. Some ports hang when they get it, so their scripts start them with `timeout -k 1 0`, which ends them a second later. The ports themselves are not part of this project.

**Graphics speed.** The driver sets the speed of the chip by how busy it is. A light game, such as one for the SNES, leaves it at its lowest speed, and then a frame misses the refresh of the TV now and then. Its sound comes late too, which crackles. So with AMD graphics, `boost.rs` holds the chip at full speed while a game runs and hands it back to the driver afterwards. If the menu crashes during a game, `rustron-session` does that.

**Terminal.** `alacritty_terminal` runs the shell on a thread of its own and keeps its screen. The menu draws that with the same shapes as everything else, and only when it changed. A program that opens its own window, such as an emulator started by hand, gets the machine and the pads like a game does, and the exit buttons end it. `tests/window` checks that on the TV, off screen, and needs `xterm`: `sudo -u player -H ./window /usr/bin/rustron-next 45`. If `/usr/local/bin/tv-shell` exists, the TV opens it instead of the shell of the account.

**Files.** Preferences are in `~/.local/state/rustron-next/state.toml`. The first start copies favorites and preferences from TV Console, whose own file stays as it is. `library.index` next to it holds the last scan, so the games are there at once. A scan at every start corrects it. Nothing watches the folders.

`Settings → Appearance → Frame meter` shows how evenly frames arrive on the TV. `--capture FILE --keys menu,down` draws any screen into a picture. `cargo test --release draw_speed -- --ignored --nocapture` measures drawing.

## On the TV

Install the package and let `/etc/greetd/config.toml` start `/usr/bin/rustron-session`. The package also lets the TV account manage Wi-Fi and set the speed of AMD graphics. There is no second menu: if Rustron Next crashes, the TV shows a text login. `sudo journalctl -b -t tv-session` says why, and `sudo tv-restart` starts the menu again.

**Desktop.** With `plasma-desktop` installed, Settings has a Desktop entry. The menu and Gamescope end, and KDE Plasma gets the whole screen as the same account. Logging out brings the menu back. Only this entry does that: `rustron-session` looks for a file that the menu leaves behind. The lock screen is off, because the account has no password to unlock it with. Messages are in `sudo journalctl -b -t tv-desktop`.

The clock appears once the console knows its time zone, for example after `sudo timedatectl set-timezone America/New_York`.
