#!/usr/bin/env bash
# Runs inside the emulator job: install, open, take screenshots, keep the log.
set -x
mkdir -p shots
APK=android/app/build/outputs/apk/debug/app-debug.apk
# let the freshly booted emulator settle (it changes settings for a while)
sleep 30
adb install -r -g "$APK"
sleep 10
adb logcat -c
adb shell am start -n com.speak2much.app/.MainActivity
sleep 25
adb exec-out screencap -p > shots/1-start.png
adb shell pidof com.speak2much.app > shots/pid-start.txt || echo "NOT RUNNING" > shots/pid-start.txt
# first start: the welcome screen; tap the middle bottom to move on, then wait
adb shell input tap 540 1900
sleep 4
adb exec-out screencap -p > shots/2-after-tap.png
adb shell input keyevent KEYCODE_BACK
sleep 3
adb exec-out screencap -p > shots/3-after-back.png
adb shell pidof com.speak2much.app > shots/pid.txt || echo "NOT RUNNING" > shots/pid.txt
# every thread's stack (Java and native), to see where it waits
adb root >/dev/null 2>&1; sleep 2
PID=$(adb shell pidof com.speak2much.app)
if [ -n "$PID" ]; then
  adb shell debuggerd -b "$PID" > shots/stacks.txt 2>&1
  adb shell kill -3 "$PID"; sleep 2
fi
adb shell 'cat /data/anr/* 2>/dev/null' > shots/anr.txt
adb shell wm size > shots/screen.txt
adb shell wm density >> shots/screen.txt
adb logcat -d > shots/logcat-all.txt
grep -iE "speak2much|AndroidRuntime|FATAL|RustPanic|panicked|DEBUG   :" shots/logcat-all.txt > shots/logcat.txt || true
exit 0
