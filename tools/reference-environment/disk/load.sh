#!/usr/bin/env bash
# Puts a board that runs the reference environment into one named state for a
# number of seconds, or switches it off. Each state is always made in the same
# way, so that measurements of different boards and days compare.
#
# usage: sudo bash load.sh idle SECONDS          nothing but this script
#        sudo bash load.sh cpu SECONDS           all four cores busy
#        sudo bash load.sh usb SECONDS DISK      reads from a USB disk, as sda
#        sudo bash load.sh hdmi SECONDS          a still picture on HDMI 0
#        sudo bash load.sh off                   shuts down
#        sudo bash load.sh alarm SECONDS         shuts down, and the clock
#                                                starts the board again
#
# The start and the end of a state are marked in the kernel log, which also
# goes to the serial console. The other output is a table with one row every
# `interval` seconds in /var/log/reference-environment/. The exit status is 0
# only if the state lasted for the seconds that were asked for.
set -euo pipefail
shopt -s nullglob
export LC_ALL=C

environment=1
interval=2
records=/var/log/reference-environment
alarm=/sys/class/rtc/rtc0/wakealarm

fail() {
    printf 'load.sh: %s\n' "$*" >&2
    exit "${status:-1}"
}

usage() {
    status=2 fail "usage: load.sh idle|cpu|hdmi|alarm SECONDS, usb SECONDS DISK, or off"
}

# mark TEXT: one line in the kernel log. The image shows only the levels 0 to 2
# on the console, so the line has level 2.
mark() {
    printf '<2>reference-environment %s: %s\n' "$environment" "$*" >/dev/kmsg
}

# sample: one row of the table. The clock is the one the cores run at, not the
# one that was asked for; the flags are those of `vcgencmd get_throttled`.
sample() {
    local uptime temperature clock flags fan name
    read -r uptime _ </proc/uptime
    read -r temperature </sys/class/thermal/thermal_zone0/temp
    clock=$(vcgencmd measure_clock arm)
    flags=$(vcgencmd get_throttled)
    fan=-
    for name in /sys/class/hwmon/hwmon*/name; do
        if [[ $(<"$name") == pwmfan ]]; then
            fan=$(<"${name%/name}/fan1_input")
        fi
    done
    printf '%s\t%s\t%s\t%s\t%s\n' \
        "$uptime" "$temperature" "${clock#*=}" "${flags#*=}" "$fan"
}

record() {
    printf 'uptime_s\tsoc_millidegrees_c\tarm_clock_hz\tthrottled\tfan_rpm\n'
    while true; do
        sample
        sleep "$interval"
    done
}

# hold NAME COMMAND...: runs the command that makes the state and keeps the
# table while it runs. Ctrl-C reaches every process of the terminal; it ends
# that command and not this script, which still marks the end. A command that
# was ended early can have the status 0, so the time that the state lasted
# counts too.
hold() {
    local name=$1 result=0 table begin end lasted
    shift
    mkdir --parents "$records"
    table=$records/load-$name-$(date --utc +%Y%m%dT%H%M%SZ).tsv
    sample >/dev/null
    record >"$table" &
    recorder=$!
    trap 'kill "$recorder" 2>/dev/null || true' EXIT
    trap : HUP INT TERM
    read -r begin _ </proc/uptime
    mark "begin $name, $seconds s"
    "$@" || result=$?
    read -r end _ </proc/uptime
    lasted=$((${end%.*} - ${begin%.*}))
    mark "end $name after $lasted s, status $result"
    printf 'table: %s\n' "$table"
    [[ $result -eq 0 && $lasted -ge $seconds ]] ||
        fail "$name ended after $lasted s of $seconds with status $result"
    kill -0 "$recorder" || fail "the table ended before the state did"
}

all_cores() {
    stress-ng --cpu 4 --cpu-method matrixprod --taskset 0-3 \
        --timeout "${seconds}s" --metrics-brief
}

read_disk() {
    fio --readonly --name=usb --filename="/dev/$disk" --rw=read --bs=1M \
        --ioengine=libaio --iodepth=8 --direct=1 \
        --time_based --runtime="$seconds"
}

# The picture stays until the input of kmstest ends, which is when `sleep`
# does. If kmstest ends first, `sleep` is ended too, with the one signal that
# cannot get lost while bash is still starting it.
show_picture() {
    local result=0 sleeper
    coproc sleep "$seconds"
    sleeper=$COPROC_PID
    kmstest --device="/dev/dri/$card" --connector=HDMI-A-1 \
        --crtc=1920x1080@60 --pattern=smpte <&"${COPROC[0]}" || result=$?
    { kill -KILL "$sleeper" && wait "$sleeper"; } 2>/dev/null || true
    return "$result"
}

[[ $# -ge 1 ]] || usage
state=$1
case $state in
off) [[ $# -eq 1 ]] || usage ;;
usb) [[ $# -eq 3 ]] || usage ;;
idle | cpu | hdmi | alarm) [[ $# -eq 2 ]] || usage ;;
*) usage ;;
esac
if [[ $state != off ]]; then
    seconds=$2
    [[ $seconds =~ ^[1-9][0-9]{0,5}$ ]] || usage
fi
[[ $EUID -eq 0 ]] || fail "it needs root"

case $state in
idle) hold idle sleep "$seconds" ;;
cpu) hold cpu all_cores ;;
usb)
    disk=$3
    [[ $disk =~ ^sd[a-z]$ && $(readlink --canonicalize "/sys/block/$disk") == */usb*/* ]] ||
        fail "$disk is not a USB disk"
    hold usb read_disk
    ;;
hdmi)
    card=
    for connector in /sys/class/drm/card*-HDMI-A-1; do
        if [[ $(<"$connector/status") == connected ]]; then
            card=${connector##*/}
            card=${card%-HDMI-A-1}
        fi
    done
    [[ -n $card ]] || fail "no display is connected to HDMI 0"
    hold hdmi show_picture
    ;;
off)
    mark "off"
    systemctl poweroff
    ;;
alarm)
    [[ $seconds -ge 60 ]] || fail "an alarm needs 60 seconds or more"
    echo 0 >"$alarm"
    echo "+$seconds" >"$alarm"
    [[ -n $(<"$alarm") ]] || fail "the clock did not take the alarm"
    mark "off, alarm in $seconds s"
    systemctl poweroff
    ;;
esac
