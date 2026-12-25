#!/usr/bin/env bash
# Installs the stored packages of the reference environment on the board that
# this disk started, without a network. It stops before it changes anything
# when the update of the bootloader's EEPROM is not switched off, and it
# records the bootloader and the packages before and after.
#
# usage: sudo bash /boot/firmware/reference-environment/install.sh
set -euo pipefail
export LC_ALL=C

environment=1
kernel=6.18.65+rpt-rpi-2712
service=rpi-eeprom-update.service
records=/var/log/reference-environment

fail() {
    printf 'install.sh: %s\n' "$*" >&2
    exit 1
}

# record NAME: what the bootloader reports, and every installed package.
record() {
    {
        vcgencmd bootloader_version
        vcgencmd bootloader_config
    } >"$records/bootloader-$1.txt"
    dpkg-query --show --showformat='${Package} ${Version} ${Architecture}\n' |
        sort >"$records/packages-$1.txt"
}

[[ $EUID -eq 0 ]] || fail "it needs root"
[[ $(systemctl show --property=LoadState --value "$service") == masked ]] ||
    fail "$service is not masked; do not start this disk again, make it anew"
shopt -s nullglob
staged=(/boot/firmware/pieeprom.* /boot/firmware/recovery.* /boot/firmware/vl805.*)
[[ ${#staged[@]} -eq 0 ]] ||
    fail "the boot partition holds an update of the EEPROM: ${staged[*]}"
[[ $(uname -r) == "$kernel" ]] || fail "the kernel is $(uname -r), not $kernel"

cd "$(dirname "$(readlink --canonicalize "$0")")"
sha256sum --check --strict --quiet packages.sha256 ||
    fail "the packages are not the registered ones"
mapfile -t packages < <(cut --characters=67- packages.sha256)

# The command line masks the service at every start; this link also does when
# the command line is changed.
systemctl mask "$service"

# The records of the time before are made once, also when this script runs
# again. The empty file says that they are complete, and it is made only when
# they are on the disk.
mkdir --parents "$records"
if [[ ! -e $records/before ]]; then
    record before
    sync
    touch "$records/before"
fi
DEBIAN_FRONTEND=noninteractive dpkg --install "${packages[@]}"
record after

cmp "$records/bootloader-before.txt" "$records/bootloader-after.txt" ||
    fail "the bootloader changed"
changed=$(comm -23 "$records/packages-before.txt" "$records/packages-after.txt")
[[ -z $changed ]] || fail "packages of the image changed: $changed"
added=$(comm -13 "$records/packages-before.txt" "$records/packages-after.txt" | wc --lines)
[[ $added -eq ${#packages[@]} ]] ||
    fail "$added packages were added, not ${#packages[@]}"

printf '%s\n' "$environment" >/etc/reference-environment
printf 'installed: reference environment %s, %s packages; records in %s\n' \
    "$environment" "$added" "$records"
