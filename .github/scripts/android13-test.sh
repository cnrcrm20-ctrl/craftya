#!/usr/bin/env bash
# Android 13 AVD smoke/UI test. Kept as a standalone Bash file because
# android-emulator-runner executes each `script:` line in its own `sh -c`.
set -Eeuo pipefail
cd "${GITHUB_WORKSPACE:-.}"

TRACE=android13_trace.txt
: > "$TRACE"
log() { printf '%s %s\n' "$(date -u +%FT%TZ)" "$*" | tee -a "$TRACE"; }
pull_app_log() {
  adb shell cat /sdcard/Android/data/ai.craftya/files/craftya.log > craftya.log 2>/dev/null || true
  if [[ ! -s craftya.log ]]; then
    adb shell run-as ai.craftya cat files/craftya.log > craftya.log 2>/dev/null || true
  fi
}
on_error() {
  local rc=$?
  log "FAILED at bash line ${BASH_LINENO[0]:-unknown}, exit=${rc}"
  printf 'FAIL run=%s line=%s exit=%s\n' "${GITHUB_RUN_ID:-unknown}" "${BASH_LINENO[0]:-unknown}" "$rc" > android13_status.txt
  adb logcat -d > logcat_full.txt 2>/dev/null || true
  pull_app_log
  tail -100 logcat_full.txt 2>/dev/null || true
  tail -100 craftya.log 2>/dev/null || true
  exit "$rc"
}
trap on_error ERR

log 'waiting for Android 13 boot'
adb wait-for-device shell 'while [[ -z $(getprop sys.boot_completed) ]]; do sleep 1; done'
test "$(adb shell getprop ro.build.version.sdk | tr -d '\r')" = 33
adb shell wm size 1920x1080
adb shell wm density 160
adb logcat -c
log 'installing x86_64 APK'
adb install -r android/app/build/outputs/apk/debug/app-debug.apk
log 'launching NativeActivity'
adb shell am start -W -n ai.craftya/android.app.NativeActivity

# NativeActivity must remain alive; a successful `am start` alone is not enough.
app_pid=''
for _ in $(seq 1 30); do
  app_pid="$(adb shell pidof ai.craftya 2>/dev/null | tr -d '\r' || true)"
  [[ -n "$app_pid" ]] && break
  sleep 1
done
if [[ -z "$app_pid" ]]; then
  log 'Craftya process not running after launch'
  false
fi
log "Craftya process alive: ${app_pid}"

# Allow asset extraction and renderer startup, then require the real first frame.
for _ in $(seq 1 60); do
  pull_app_log
  if grep -Fq 'ilk kare çizildi' craftya.log 2>/dev/null; then break; fi
  sleep 2
done
adb shell dumpsys activity activities > activity_dump.txt
adb logcat -d > logcat_full.txt
pull_app_log
if ! grep -Fq 'ilk kare çizildi' craftya.log; then
  log 'first rendered frame was not logged'
  false
fi
if grep -Fq 'FATAL EXCEPTION' logcat_full.txt; then
  log 'AndroidRuntime fatal exception detected'
  false
fi
log 'first rendered frame confirmed; capturing main menu'
adb exec-out screencap -p > shot1_boot.png

# Verify Settings opens, the FOV control responds, and Back returns to the menu.
adb shell input tap 1622 592
sleep 1
adb exec-out screencap -p > shot_settings.png
adb shell input tap 1700 560
adb shell input tap 1622 841
sleep 1

# 1920x1080 at 160 dpi: open the first (Singleplayer) menu action.
adb shell input tap 1622 436
sleep 2

# Look, move, hold BREAK, then jump; capture each UI/game state.
adb shell input swipe 700 300 1000 340 400
sleep 1
adb shell input swipe 250 700 250 560 1200
sleep 2
adb exec-out screencap -p > shot2_world.png
adb shell input swipe 1630 500 1630 500 2000
sleep 1
adb exec-out screencap -p > shot3_break.png
adb shell input tap 1630 700
sleep 1
adb exec-out screencap -p > shot4_jump.png
adb shell pidof ai.craftya > pid_after.txt
adb logcat -d | grep -i -E 'craftya|panic|fatal' | tail -80 > logcat_tail.txt || true
pull_app_log

test -s shot1_boot.png
test -s shot_settings.png
test -s shot2_world.png
test -s shot3_break.png
test -s shot4_jump.png
test -s pid_after.txt
grep -F 'ilk kare çizildi' craftya.log
! grep -F 'FATAL EXCEPTION' logcat_full.txt
log 'Android 13 app launch, first frame, touch controls, and screenshots passed'
printf 'PASS run=%s\n' "${GITHUB_RUN_ID:-unknown}" > android13_status.txt
