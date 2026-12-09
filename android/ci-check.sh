#!/usr/bin/env bash
# Runs inside the emulator job: a real server on the CI machine (the emulator
# reaches it at 10.0.2.2), the app set up to connect to it, screenshots of
# each step and the log.
set -x
mkdir -p shots
APK=android/app/build/outputs/apk/debug/app-debug.apk
shot() { sleep "${2:-3}"; adb exec-out screencap -p > "shots/$1.png"; }
# a finger stays on the glass ~100 ms; "input tap" is instant
tap() {
  # the emulator's own launcher sometimes shows "isn't responding": close it first
  adb shell am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS > /dev/null 2>&1 || true
  adb shell input swipe "$1" "$2" "$1" "$2" 150
}

# the emulator is a Pixel 6 (1080x2400)
adb shell wm size > shots/screen.txt
# let the freshly booted emulator settle (it changes settings for a while)
sleep 30

# the server
mkdir -p /tmp/s2mdata
S2M_DATA=/tmp/s2mdata S2M_NAME="CI test server" S2M_DESCRIPTION="Server for the Android check" \
  ./target/release/speak2much-server > shots/server.log 2>&1 &
sleep 2

adb install -r -g "$APK"
sleep 10
# settings: welcome screen done, one server, connect on start
cat > /tmp/settings.json <<'JSON'
{"nickname":"Phone","onboarded":true,"auto_connect":true,
 "bookmarks":[{"label":"CI","host":"10.0.2.2","port":9987,"nickname":"Phone","server_password":"","admin_password":"","server_key":""}],
 "last_connection":{"label":"CI","host":"10.0.2.2","port":9987,"nickname":"Phone","server_password":"","admin_password":"","server_key":""}}
JSON
adb push /tmp/settings.json /data/local/tmp/settings.json
adb shell run-as com.speak2much.app mkdir -p files
adb shell run-as com.speak2much.app cp /data/local/tmp/settings.json files/settings.json

adb logcat -c
adb shell settings put global hide_error_dialogs 1 || true
adb shell am start -n com.speak2much.app/.MainActivity
shot 1-start 20
adb shell pidof com.speak2much.app > shots/pid-start.txt || echo "NOT RUNNING" > shots/pid-start.txt
# the chat button in the bottom bar (middle of five)
tap 540 2270
shot 2-chat
# type a message
tap 450 2120
sleep 1
adb shell input text "hello%sfrom%sAndroid"
shot 3-typing
adb shell input keyevent KEYCODE_ENTER
shot 4-sent
# back: the keyboard goes away, then the chat (rooms again); then options
adb shell input keyevent KEYCODE_BACK
sleep 1
adb shell input keyevent KEYCODE_BACK
shot 5-back
tap 750 2250
shot 6-options
adb shell input keyevent KEYCODE_BACK
shot 7-closed
# home (still connected)
adb shell input keyevent KEYCODE_BACK
shot 8-home

adb shell pidof com.speak2much.app > shots/pid.txt || echo "NOT RUNNING" > shots/pid.txt
adb shell dumpsys window windows > shots/windows.txt
adb shell dumpsys window | grep -E "mCurrentFocus|mFocusedApp|mFocusedWindow" > shots/focus.txt
adb shell dumpsys input > shots/input.txt
adb shell dumpsys activity services com.speak2much.app | grep -E "ServiceRecord|isForeground" > shots/services.txt
adb logcat -d > shots/logcat-all.txt
grep -iE "speak2much|AndroidRuntime|FATAL|RustPanic|panicked|oboe|AAudio" shots/logcat-all.txt | grep -v AppsFilter > shots/logcat.txt || true
exit 0
