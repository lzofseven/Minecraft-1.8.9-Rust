#!/usr/bin/env bash
# Builds the experimental Android APK (arm64) from the `mc-android` crate.
#
# Needs: rustup target aarch64-linux-android, the Android SDK (build-tools 34, platform android-34), the NDK and a JDK (javac).
#   ANDROID_HOME      SDK folder (default /opt/android-sdk)
#   ANDROID_NDK_HOME  NDK folder (default: the newest one in $ANDROID_HOME/ndk)
#   APK_KEYSTORE      keystore to sign with (default: a debug keystore created in target/android/)
#   APK_KEYSTORE_PASS its password (default "android", the debug one)
#   ANDROID_ABI       arm64 (default, phones) or x86_64 (the Android emulator, for testing)
#   APK_VERSION_NAME  versionName (default: the workspace version)
#   APK_VERSION_CODE  versionCode (default 2; raise it on every published APK so Android accepts the update)
#   APK_PACKAGE       package name (default io.github.lzofseven.minecraft189rust; the mods APK uses another one so both
#                     install side by side)
#   APK_LABEL         app name on the launcher (default "Minecraft 1.8.9 Rust")
#   APK_SUFFIX        extra suffix on the output file name (e.g. "-mods")
#
# Output: target/android/minecraft-1.8.9-rust-arm64.apk (or -x86_64.apk)
set -euo pipefail

cd "$(dirname "$0")/.."
SDK="${ANDROID_HOME:-/opt/android-sdk}"
NDK="${ANDROID_NDK_HOME:-$(ls -d "$SDK"/ndk/* 2>/dev/null | sort -V | tail -1)}"
API=26
BT="$SDK/build-tools/34.0.0"
PLATFORM="$SDK/platforms/android-34/android.jar"
case "${ANDROID_ABI:-arm64}" in
    arm64) TARGET=aarch64-linux-android ABI=arm64-v8a SUFIXO=arm64 ;;
    x86_64) TARGET=x86_64-linux-android ABI=x86_64 SUFIXO=x86_64 ;;
    *) echo "ANDROID_ABI inválido: ${ANDROID_ABI} (use arm64 ou x86_64)" >&2; exit 1 ;;
esac

command -v javac >/dev/null || { echo "faltando: javac (JDK)" >&2; exit 1; }
for f in "$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin" "$BT/aapt2" "$BT/d8" "$PLATFORM"; do
    [ -e "$f" ] || { echo "faltando: $f" >&2; exit 1; }
done
TC="$NDK/toolchains/llvm/prebuilt/linux-x86_64"

T_="${TARGET//-/_}"
export "CC_${T_}=$TC/bin/${TARGET}${API}-clang"
export "CXX_${T_}=$TC/bin/${TARGET}${API}-clang++"
export "AR_${T_}=$TC/bin/llvm-ar"
export "CARGO_TARGET_${T_^^}_LINKER=$TC/bin/${TARGET}${API}-clang"
export ANDROID_NDK_HOME="$NDK" ANDROID_NDK_ROOT="$NDK"

cargo build --release --target "$TARGET" -p mc-android

OUT=target/android
STAGE="$OUT/stage"
rm -rf "$STAGE" && mkdir -p "$STAGE/lib/$ABI"
cp "target/$TARGET/release/libmcclient.so" "$STAGE/lib/$ABI/"
# Audio (cpal/oboe) is C++: the shared runtime goes in the APK.
cp "$TC/sysroot/usr/lib/$TARGET/libc++_shared.so" "$STAGE/lib/$ABI/"
"$TC/bin/llvm-strip" "$STAGE/lib/$ABI/"*.so

VERSION="${APK_VERSION_NAME:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"
CODE="${APK_VERSION_CODE:-2}"
cat > "$OUT/AndroidManifest.xml" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="${APK_PACKAGE:-io.github.lzofseven.minecraft189rust}"
    android:versionCode="$CODE" android:versionName="$VERSION">
    <uses-sdk android:minSdkVersion="$API" android:targetSdkVersion="34" />
    <uses-permission android:name="android.permission.INTERNET" />
    <uses-feature android:glEsVersion="0x00030000" android:required="true" />
    <application android:label="${APK_LABEL:-Minecraft 1.8.9 Rust}" android:icon="@mipmap/ic_launcher"
        android:roundIcon="@mipmap/ic_launcher" android:hasCode="true" android:extractNativeLibs="true">
        <activity android:name="io.github.lzofseven.mcrs.Jogo" android:exported="true"
            android:screenOrientation="sensorLandscape"
            android:theme="@style/Tema"
            android:configChanges="orientation|screenSize|screenLayout|keyboardHidden|keyboard|navigation">
            <meta-data android:name="android.app.lib_name" android:value="mcclient" />
            <intent-filter>
                <action android:name="android.intent.action.MAIN" />
                <category android:name="android.intent.category.LAUNCHER" />
            </intent-filter>
        </activity>
        <!-- A pasta do jogo no app Arquivos (mc-android/java/.../PastaProvider.java). -->
        <provider android:name="io.github.lzofseven.mcrs.PastaProvider"
            android:authorities="${APK_PACKAGE:-io.github.lzofseven.minecraft189rust}.pasta"
            android:exported="true" android:grantUriPermissions="true"
            android:permission="android.permission.MANAGE_DOCUMENTS">
            <intent-filter>
                <action android:name="android.content.action.DOCUMENTS_PROVIDER" />
            </intent-filter>
        </provider>
    </application>
</manifest>
EOF

# Ícone (mc-android/res, gerado por scripts/gen_icone_android.py a partir de docs/logo.png).
rm -f "$OUT/res.zip"
"$BT/aapt2" compile --dir mc-android/res -o "$OUT/res.zip"
"$BT/aapt2" link -o "$OUT/base.apk" --manifest "$OUT/AndroidManifest.xml" -I "$PLATFORM" "$OUT/res.zip"
# O pouco de Java (tela cheia e a pasta do jogo no app Arquivos): javac contra o android.jar e d8 para classes.dex.
rm -rf "$OUT/java" && mkdir -p "$OUT/java/classes" "$OUT/java/dex"
javac -source 8 -target 8 -nowarn -Xlint:-options -encoding UTF-8 -bootclasspath "$PLATFORM" -d "$OUT/java/classes" \
    $(find mc-android/java -name '*.java' | sort)
"$BT/d8" --release --min-api "$API" --lib "$PLATFORM" --output "$OUT/java/dex" $(find "$OUT/java/classes" -name '*.class' | sort)
cp "$OUT/java/dex/classes.dex" "$STAGE/classes.dex"
# Bibliotecas sem compressão (o zipalign -p alinha na página e o Android carrega direto do APK).
python3 - "$STAGE" "$OUT/base.apk" <<'PY'
import os, sys, zipfile
stage, apk = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(apk, "a") as z:
    z.write(os.path.join(stage, "classes.dex"), "classes.dex", compress_type=zipfile.ZIP_DEFLATED)
    for raiz, _, arquivos in os.walk(os.path.join(stage, "lib")):
        for a in sorted(arquivos):
            caminho = os.path.join(raiz, a)
            z.write(caminho, os.path.relpath(caminho, stage), compress_type=zipfile.ZIP_STORED)
PY
"$BT/zipalign" -f -p 4 "$OUT/base.apk" "$OUT/aligned.apk"

KS="${APK_KEYSTORE:-$OUT/debug.keystore}"
if [ ! -f "$KS" ]; then
    keytool -genkeypair -keystore "$KS" -storepass android -keypass android -alias debug \
        -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Android Debug,O=Android,C=US" >/dev/null
fi
APK="$OUT/minecraft-1.8.9-rust${APK_SUFFIX:-}-$SUFIXO.apk"
"$BT/apksigner" sign --ks "$KS" --ks-pass "pass:${APK_KEYSTORE_PASS:-android}" --out "$APK" "$OUT/aligned.apk"
"$BT/apksigner" verify "$APK"
rm -rf "$OUT/base.apk" "$OUT/aligned.apk" "$OUT/res.zip" "$OUT/java"
ls -l "$APK"
