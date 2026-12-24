# Reference environment

**Nothing here has been run on a board yet.** The files were checked on a
computer only: the digests of the image and of the packages, the syntax of the
scripts, and the check program on made-up disks. What this page says about the
behaviour of a board comes from the image's own files and from the
documentation it cites. Whoever makes the first disk and starts it changes this
paragraph to what was seen.

The reference environment is one fixed Raspberry Pi OS image with fixed
packages and settings. Measurements of a Raspberry Pi 5 and of a Raspberry Pi
Compute Module 5 (CM5) that need a running Linux use it, so that two boards, or
one board on two days, are measured under the same software. A measurement
record names the version of the environment, which is `version` in
[`manifest.toml`](manifest.toml).

A result from it is a reference and nothing more. It says nothing about krepi,
which measures its own behaviour on its own system; a Raspberry Pi 5 does not
stand for a CM5; and a bare board does not stand for the device.

## What it consists of

[`manifest.toml`](manifest.toml) is the definition: the name, size and SHA-256
of the image; the name, version, architecture, SHA-256 and address of every
package; and the SHA-256 of every file that a disk gets.

| File of `disk/` | On the boot partition | What it is |
| --- | --- | --- |
| `config-pi5.txt` | `config.txt` | the card of a Raspberry Pi 5: the settings of the image and no other |
| `config-cm5.txt` | `config.txt` | the USB disk of a CM5: the settings of the image, the USB current setting, and `dtparam=sd=off` |
| `config-cm5-write-test.txt` | `config.txt` | the same disk during a test that writes the eMMC: `dtparam=sd_cqe=0` and `dtparam=sd_poll_once` in place of `dtparam=sd=off` |
| `cmdline.txt` | `cmdline.txt` | the image's kernel command line and one word more, which switches off the update of the bootloader's EEPROM |
| `user-data` | `user-data` | the user of the disk, with placeholders |
| `install.sh` | `reference-environment/install.sh` | installs the packages from the disk |
| `load.sh` | `reference-environment/load.sh` | puts the board into a named load state |
| `packages.sha256` | `reference-environment/packages.sha256` | the digests that `install.sh` compares |

The tools added to the image are `evtest`, `fio`, `i2c-tools`, `iperf3`,
`libdrm-tests`, `mmc-utils`, `stress-ng` and `trace-cmd`. With what they need
they are 53 packages, about 72 MB; none of them replaces a package of the
image.

### The configurations of a CM5

A CM5 with eMMC starts from a USB disk here, and the eMMC stays out of reach:
`dtparam=sd=off` switches its controller off. A test that writes the eMMC needs
it, so for the sessions of such a test, and only for those, the disk gets
`config-cm5-write-test.txt`. **After the last session put `config-cm5.txt` back
and check the disk again.** These files give no permission to write an eMMC;
nothing in this directory does so.

A Raspberry Pi 5 starts from a microSD card, so its card must not have
`dtparam=sd=off`, and the check refuses it. The device tree of the Raspberry
Pi 5 in this image has no parameter `sd`, so the line probably has no effect
there; that is an inference, not something seen.

`usb_max_current_enable=1` is in both configurations of the CM5 and not in that
of the Raspberry Pi 5.

- It assumes a supply of 5 V and 5 A. It does not make a supply give more.
- The official sources differ on what it does on a CM5. The paper on moving
  from a Compute Module 4 says that it is in effect always 1 on a CM5; the
  documentation of the compute modules gives a limit of 600 mA for peripherals
  on a 5 V, 3 A supply; and the datasheet of the Compute Module 5 IO Board says
  that a switch limits its two USB 3.0 ports to about 1.2 A together. kyto has
  not measured which holds.
- The bootloader releases from 2026-09-23 on had a fault with this setting that
  was fixed on 2026-10-21; with one of them the line may have no effect. The
  release notes put the fix under "pi5" and do not say whether a CM5 had the
  fault.
- When the IO board is fed from another supply than the USB-C one, whoever does
  that decides whether the line stays, and records it.

### The update of the bootloader's EEPROM

The image starts `rpi-eeprom-update` at every start. On a board whose bootloader
is older than 2025-05-08 it updates the bootloader without asking. With the
settings of this image it mostly copies the update to the boot partition, and
the next start writes it; on a bootloader that keeps two copies of itself it can
write at once. A measurement must not change the board, so the update is
switched off before the first start: `systemd.mask=rpi-eeprom-update.service` on
the kernel command line masks the service at every start, the first one
included. The check program and `install.sh` also refuse a boot partition that
holds the files of such an update, since a later start would still apply them.
`install.sh` records the version and the settings of the bootloader before and
after it installs the packages, and stops with an error if they differ.

## Making a disk

This takes a Mac with the toolchain of this repository and Homebrew's
`openssl@3`. Commands start in the root of the repository unless a step says
otherwise. `<N>` is the number of the disk and `<store>` a directory outside
the repository, written as an absolute path.

1. **Get the image and check it.** Download the image from its address in the
   manifest to `<store>`.

   ```sh
   cargo run --locked --manifest-path tools/Cargo.toml \
     --package kyto-reference-environment -- \
     image <store>/2026-12-22-raspios-trixie-arm64-lite.img.xz
   ```

   If it is refused, stop: do not take another image or another version.

2. **Get the packages and check them.** Keep the directory: the archive of
   Raspberry Pi drops old versions, and a disk can be made again only from the
   files.

   ```sh
   mkdir <store>/packages
   sed -n 's/^url = "\(.*\.deb\)"$/\1/p' tools/reference-environment/manifest.toml |
     (cd <store>/packages && xargs -n 1 curl --fail --location --remote-name)
   cargo run --locked --manifest-path tools/Cargo.toml \
     --package kyto-reference-environment -- packages <store>/packages
   ```

3. **Unpack the image and write it.** `diskutil list external physical` shows
   the disks; compare the size and the name, because the next commands erase
   disk `<N>`.

   ```sh
   compression_tool -decode -a lzma \
     -i <store>/2026-12-22-raspios-trixie-arm64-lite.img.xz -o <store>/image.img
   shasum -a 256 <store>/image.img
   diskutil unmountDisk /dev/disk<N>
   sudo dd if=<store>/image.img of=/dev/rdisk<N> bs=4m
   ```

   The digest must be the one of `[image.unpacked]` in the manifest.

4. **Read the system partition back.** macOS mounts the boot partition as soon
   as the disk is written and may write to it, so only the other partition is
   compared, with `[image.system_partition]` in the manifest.

   ```sh
   sudo dd if=/dev/rdisk<N>s2 bs=1m | shasum -a 256
   ```

5. **Copy the files.** The boot partition has the name `bootfs`; `<boot>` is
   the directory where `diskutil info disk<N>s1` says that it is mounted. Take
   the `config.txt` of the board: `config-pi5.txt` or `config-cm5.txt`.

   ```sh
   cd tools/reference-environment/disk
   cp config-cm5.txt <boot>/config.txt
   cp cmdline.txt user-data <boot>/
   mkdir -p <boot>/reference-environment/packages
   cp install.sh load.sh packages.sha256 <boot>/reference-environment/
   cp <store>/packages/*.deb <boot>/reference-environment/packages/
   ```

6. **Fill in the placeholders** in `<boot>/user-data`, and nowhere else.
   `@USER_NAME@` becomes a user name in lower case, `@PASSWORD_HASH@` the
   output of the command below, which asks for the password, and
   `@SSH_PUBLIC_KEY@` the one line of a public key. The password is for the
   serial console and the screen; SSH takes the key only.

   ```sh
   "$(brew --prefix openssl@3)/bin/openssl" passwd -6
   ```

   The filled-in file stays on the disk and with whoever made it. Do not commit
   it, and do not copy it into a record.

7. **Check the disk, before it starts a board.** Name the configuration that
   the disk is meant to have.

   ```sh
   cargo run --locked --manifest-path tools/Cargo.toml \
     --package kyto-reference-environment -- \
     disk --configuration cm5 <boot>
   diskutil eject /dev/disk<N>
   ```

   Do not put a disk that was refused into a board.

8. **Start the board and install the packages.** The first start enlarges the
   system partition and makes the user, which takes longer than a later start.
   Log in on the screen, by SSH over the wired network, or on the serial
   console, which is the debug UART of the board; a CM5 has only test points
   for it. Then run:

   ```sh
   sudo bash /boot/firmware/reference-environment/install.sh
   ```

   Keep the files that it writes in `/var/log/reference-environment/` with the
   raw files of the measurement.

The disk names no network. The wired port takes an address by DHCP, and the
radio stays unconfigured, which also keeps it out of a measurement.

## Checking a disk

`kyto-reference-environment` compares; it changes nothing. Its exit status is 0
when everything is as registered, 1 when it refuses, with one line for each
difference, and 2 when it could not read something or the command line is wrong.

| When | Command | What may differ |
| --- | --- | --- |
| After step 1 | `image <file>` | nothing |
| After step 2 | `packages <directory>` | nothing |
| Before the first start | `disk --configuration <name> <boot partition>` | the values in place of the placeholders |
| After every change of the configuration, and before every session with a disk that has started a board | `disk --started --configuration <name> <boot partition>` | the same, and the two changes that the first start makes to `cmdline.txt`: it removes `resize` and gives the root partition a new identifier |

The names of the configurations are `pi5`, `cm5` and `cm5-write-test`. The check
compares, byte for byte, what a Raspberry Pi 5 or a CM5 reads from the boot
partition: the kernel, the initial RAM disk, the device trees and the overlays
of the image, and the files of `disk/`. It compares the packages too, and
refuses every other name at the top of the boot partition except those that
macOS writes. It says nothing about the files of the image for other boards, or
about an overlay that nothing loads.

It never shows a value that was filled in. For `user-data` it reports the line
and the placeholder, and for a line in another file that kyto does not hold,
only the number of the line.

It does not know one disk from another, and it does not read the system
partition of a disk that has started a board. What is installed there is in the
records of `install.sh`.

## Load states

`load.sh` makes each state in one fixed way. On a board, in
`/boot/firmware/reference-environment/`:

| Command | State |
| --- | --- |
| `sudo bash load.sh idle <seconds>` | nothing runs but the script |
| `sudo bash load.sh cpu <seconds>` | `stress-ng` multiplies matrices (`matrixprod`) on all four cores |
| `sudo bash load.sh usb <seconds> <disk>` | `fio` reads a USB disk, such as `sda`, from its start in blocks of 1 MiB, eight at a time |
| `sudo bash load.sh hdmi <seconds>` | the SMPTE colour bars on HDMI 0 at 1920 × 1080 and 60 Hz |
| `sudo bash load.sh off` | an orderly shutdown |
| `sudo bash load.sh alarm <seconds>` | an orderly shutdown, after which the real-time clock starts the board again |

The start and the end of a state are lines in the kernel log that begin with
`reference-environment`. They have the level "critical", because the image shows
nothing less urgent on the serial console. During a state the script writes a
table to `/var/log/reference-environment/`, one row every 2 seconds: the time
since the start of the board, the temperature of the processor, the clock that
the cores run at, the flags of `vcgencmd get_throttled` in hexadecimal, and the
speed of the fan, or `-` without one. Bits 0 to 3 of the flags say that now
there is an under-voltage, a capped clock, throttling, or the soft temperature
limit; bits 16 to 19 say that there was one since the start.

After `off` and `alarm` the 5 V supply stays on. How much a board then draws
depends on the setting `POWER_OFF_ON_HALT` of its bootloader, which the records
of `install.sh` contain; the scripts do not change it. A bootloader older than
2025-06-29 with that setting at 0, which is the default of the Raspberry Pi 5,
may not wake at the alarm.

No script here has a command that writes the eMMC, the bootloader's EEPROM or
one-time-programmable memory. A test looks for the names of such commands; it
finds a mistake, and does not prove that there is none.

## Keeping it the same

- Do not run `apt upgrade`, and do not install other packages. Either makes
  another environment, and a newer `rpi-eeprom` would run its update again. A
  disk on which it happened is written anew.
- Do not edit the files on a disk, apart from the placeholders and the change of
  the configuration.
- A new image, package, setting or script is a change of `manifest.toml` with a
  new `version`, also in the two scripts. Results of different versions are not
  put into one series.

## Sources

The image, its checksum and its list of packages are published by
[Raspberry Pi](https://downloads.raspberrypi.com/raspios_lite_arm64/images/raspios_lite_arm64-2026-12-22/).
The behaviour of the update service was read in the scripts of the package
`rpi-eeprom` 28.41-1 inside the image. The other statements come from the
[official documentation](https://github.com/raspberrypi/documentation/tree/691dd2728542b8fe9942d92e195616a04547ee27/documentation/asciidoc/computers)
at that commit: the bootloader's settings and the wake alarm from
`raspberry-pi/eeprom-bootloader.adoc` and `raspberry-pi/rtc.adoc`, the flags and
the clock from `os/graphics-utilities.adoc` and `config_txt/overclocking.adoc`,
the serial console from `configuration/interfaces.adoc`, and the limit of 600 mA
from `compute-module/introduction.adoc`. The limit of about 1.2 A is in section
2.3 of the datasheet of the Compute Module 5 IO Board (RP-008182-DS-2), and the
sentence about the setting that is always 1 is in Raspberry Pi's white paper
"Transitioning from Compute Module 4 to Compute Module 5".
