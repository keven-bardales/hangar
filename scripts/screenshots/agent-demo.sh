#!/usr/bin/env bash
# Stands in for Claude Code in the sample sessions: draws a still screen of a made-up
# conversation and waits, so the terminal view has something to show and nothing real runs.
# The arguments Hangar adds (--resume <id>, --continue) are ignored.

name=$(basename "$PWD")
dim=$'\e[2m' bold=$'\e[1m' accent=$'\e[38;5;173m' green=$'\e[32m' red=$'\e[31m'
blue=$'\e[38;5;75m' reset=$'\e[0m'
line() { printf '%s\n' "$*"; }

# Claude Code hides the terminal cursor; so does this stand-in.
printf '\e[?25l\e[2J\e[H'
line "$accent✻$reset ${bold}Welcome to the agent$reset"
line "  ${dim}cwd: ~/code/$name$reset"
line
case $name in
  mobile-app)
    line "$dim>$reset Upgrade the app to Expo SDK 53 and fix whatever breaks"
    line
    line "$green●$reset Bash(npx expo install expo@^53.0.0 --fix)"
    line "  ⎿  ${dim}› Installing 14 SDK 53 compatible native modules$reset"
    line "     ${dim}✔ Updated package.json and package-lock.json$reset"
    line
    line "$green●$reset Bash(npx expo-doctor)"
    line "  ⎿  $red✖$reset ${dim}app/player.tsx imports expo-av, removed in SDK 53$reset"
    line "     $red✖$reset ${dim}app/recorder.tsx imports expo-av, removed in SDK 53$reset"
    line
    line "$green●$reset Expo 53 is installed. Two screens still use expo-av; moving them"
    line "  to expo-audio now."
    line
    line "$accent✻ Editing app/player.tsx… (38s · esc to interrupt)$reset"
    line
    line "$dim──────────────────────────────────────────────────────────$reset"
    line "> "
    line "$dim──────────────────────────────────────────────────────────$reset"
    line "  ${dim}? for shortcuts$reset"
    ;;
  *)
    line "$dim>$reset Invoices in EUR are off by one cent when they have more than 20"
    line "  lines. Find out why and fix it."
    line
    line "$green●$reset Read(invoice/total.go)"
    line "  ⎿  ${dim}Read 42 lines$reset"
    line
    line "$green●$reset The tax is rounded per line and then summed, so 23 lines can drift"
    line "  by a cent. Rounding once on the sum fixes it, but it changes the total"
    line "  of invoices already sent."
    line
    line "$blue╭──────────────────────────────────────────────────────╮$reset"
    line "$blue│$reset ${bold}Should old invoices keep their total?$reset                $blue│$reset"
    line "$blue│$reset                                                      $blue│$reset"
    line "$blue│$reset $blue❯ 1. Keep the totals of invoices already sent$reset        $blue│$reset"
    line "$blue│$reset   2. Recalculate every open invoice                  $blue│$reset"
    line "$blue│$reset   3. Type something else                             $blue│$reset"
    line "$blue╰──────────────────────────────────────────────────────╯$reset"
    ;;
esac
exec sleep 86400
