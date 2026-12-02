#!/bin/sh
# Captures the popover with live data and frames each capture as a 2880×1800 Mac App Store
# screenshot. Raw captures go to screenshots/raw, framed ones (the README uses these) to
# screenshots/framed. Takes about 20s: the captures run in parallel, each filling its graph first.
set -eu
cd "$(dirname "$0")/.."

./scripts/bundle.sh
stats=build/Stats.app/Contents/MacOS/stats
mkdir -p screenshots/raw screenshots/framed

# name | snapshot flags | headline | subhead
screens='cpu||Your Mac at a glance.|CPU and memory in the menu bar. One click for history, every core and the busiest processes.
memory|--memory|Memory, the way Activity Monitor splits it.|App, wired and compressed memory over two minutes, with pressure and swap.
quit|--hover|Quit what is slowing you down.|Hover a process and click its ✕. Apps get to save first; ⌥ force quits.
dark|--dark|At home in dark mode.|Native AppKit, drawn by hand. It follows your appearance and Increase Contrast.
memory-dark|--memory --dark|17 MB. A fraction of a percent of CPU.|The expensive work only runs while the popover is open.'

# The loop runs in the pipe's subshell, so the waits have to be in there too. Each capture is
# waited for by pid: a bare `wait` succeeds even when one failed, and the stale capture from the
# last run would be framed as if it were new.
echo "$screens" | {
    pids=
    while IFS='|' read -r name flags _ _; do
        # $flags is unquoted on purpose: it holds zero or more separate flags.
        # shellcheck disable=SC2086
        "$stats" --snapshot "screenshots/raw/$name.png" $flags &
        pids="$pids $!"
    done
    for pid in $pids; do
        wait "$pid"
    done
}

frame=$(mktemp -d)/frame
swiftc -O -o "$frame" scripts/frame.swift
echo "$screens" | while IFS='|' read -r name _ headline subhead; do
    "$frame" "screenshots/framed/$name.jpg" "screenshots/raw/$name.png" Resources/AppIcon.icns \
        "$headline" "$subhead"
done
echo "wrote screenshots/raw and screenshots/framed"
