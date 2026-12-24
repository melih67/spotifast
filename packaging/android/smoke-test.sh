#!/usr/bin/env bash
# Install the app on the running emulator, use it a little and check that it survives:
#   packaging/android/smoke-test.sh APP.apk NAME
set -euo pipefail

app=io.github.melih67.spotifast
shot() {
    adb exec-out screencap -p >"screen-$name-$1.png"
}
alive() {
    adb shell pidof $app >/dev/null || { echo "not running after: $1"; exit 1; }
}
name=$2
trap 'adb logcat -d -b events -v brief | grep melih67 | tail -40; adb logcat -d -v brief | grep -iE "spotifast|AndroidRuntime|DEBUG|RustStdout|ActivityManager.*melih67" | tail -80' EXIT

adb install "$1"
adb shell input keyevent KEYCODE_WAKEUP
adb shell am start -W -n $app/android.app.NativeActivity
sleep 12
shot start
alive start
if [[ $name == tv ]]; then
    # The sign-in button is selected; OK shows the code. The arrows then lead to the menu.
    adb shell input keyevent KEYCODE_DPAD_CENTER
    sleep 5
    shot code
    for key in DPAD_UP DPAD_RIGHT; do
        adb shell input keyevent KEYCODE_$key
        sleep 1
    done
    shot focus
else
    # The search tab, then its field.
    read -r width height < <(adb shell wm size | sed 's/.*: //; s/x/ /')
    adb shell input tap $((width * 3 / 8)) $((height - 130))
    sleep 2
    adb shell input tap $((width / 2)) 220
    sleep 3
    adb shell input text hello
    sleep 3
    shot search
fi
alive typing
# Leaving and returning takes the window away and gives it back.
adb shell input keyevent KEYCODE_HOME
sleep 3
adb shell am start -W -n $app/android.app.NativeActivity
sleep 4
shot return
alive returning
if [[ $name == phone ]]; then
    # Another system theme makes Android recreate the window, which nobody can opt out of.
    before=$(adb shell pidof $app)
    adb shell cmd overlay enable-exclusive --category com.android.internal.systemui.navbar.threebutton
    sleep 10
    shot theme
    alive "a new system theme"
    echo "process before and after a new system theme: $before $(adb shell pidof $app)"
fi
# Back leaves the app from its first page; starting it again has to work.
for _ in 1 2 3 4; do
    adb shell input keyevent KEYCODE_BACK
    sleep 1
done
sleep 2
adb shell am start -W -n $app/android.app.NativeActivity
sleep 8
shot again
alive "starting again"
