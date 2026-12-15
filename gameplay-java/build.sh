#!/bin/sh
# Builds and tests the Java fallback. No Gradle or Maven needed: the package has
# no dependencies, which keeps the fallback buildable on a stripped CI image.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
cd "$here"

if [ -n "${JAVA_HOME:-}" ]; then
  javac="$JAVA_HOME/bin/javac"
  java="$JAVA_HOME/bin/java"
else
  javac=$(command -v javac || true)
  java=$(command -v java || true)
fi

if [ -z "$javac" ] || [ -z "$java" ]; then
  echo "javac/java not found. Install a JDK 17+ or set JAVA_HOME." >&2
  exit 1
fi

rm -rf build
mkdir -p build/classes build/include build/native

find src/main/java -name '*.java' > build/sources.txt
"$javac" -encoding UTF-8 -d build/classes @build/sources.txt
"$javac" -h build/include -d build/classes @build/sources.txt

# The JNI shim only needs the JDK headers; libtsbe_native is resolved at run
# time, so a machine without the Rust library can still compile it.
cc -shared -fPIC -O2 -Wall -Wextra \
  -I"$(dirname "$(dirname "$javac")")/include" \
  -I"$(dirname "$(dirname "$javac")")/include/linux" \
  -Ibuild/include \
  jni/tsbe_jni.c -o build/native/libtsbe_jni.so

"$java" -cp build/classes sh.tsbe.fallback.SelfTest

echo
echo "JNI shim: build/native/libtsbe_jni.so"
echo "Run the app with -Djava.library.path=build/native (and libtsbe_native.so beside it)."
