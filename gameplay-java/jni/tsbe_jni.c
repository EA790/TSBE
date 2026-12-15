/*
 * JNI shim over the tsbe-native C ABI.
 *
 * This file contains no engine logic: every call is forwarded to the symbol the
 * Rust crate already exports. Build it against the JDK headers, then keep
 * libtsbe_jni.so and libtsbe_native.so in the same directory.
 */
#include <jni.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

extern void tsbe_worker_start(void);
extern uint64_t tsbe_submit_navmesh_path(const char *rows, float from_x, float from_z,
                                         float to_x, float to_z);
extern char *tsbe_take_json(uint64_t id);
extern char *tsbe_wait_json(uint64_t id);
extern char *tsbe_run_now(const char *kind);
extern void tsbe_free_string(char *pointer);

static char *copy_utf(JNIEnv *env, jstring text) {
    if (text == NULL) {
        return NULL;
    }
    const char *chars = (*env)->GetStringUTFChars(env, text, NULL);
    if (chars == NULL) {
        return NULL;
    }
    size_t length = strlen(chars);
    char *copy = (char *)malloc(length + 1);
    if (copy != NULL) {
        memcpy(copy, chars, length + 1);
    }
    (*env)->ReleaseStringUTFChars(env, text, chars);
    return copy;
}

/* Takes ownership of a Rust string, copies it into the JVM, then frees it. */
static jstring take_utf(JNIEnv *env, char *owned) {
    if (owned == NULL) {
        return NULL;
    }
    jstring result = (*env)->NewStringUTF(env, owned);
    tsbe_free_string(owned);
    return result;
}

JNIEXPORT void JNICALL
Java_sh_tsbe_fallback_NativeBridge_workerStart(JNIEnv *env, jclass type) {
    (void)env;
    (void)type;
    tsbe_worker_start();
}

JNIEXPORT jlong JNICALL
Java_sh_tsbe_fallback_NativeBridge_submitNavMeshPath(JNIEnv *env, jclass type, jstring rows,
                                                     jfloat from_x, jfloat from_z,
                                                     jfloat to_x, jfloat to_z) {
    (void)type;
    char *copy = copy_utf(env, rows);
    if (copy == NULL) {
        return 0;
    }
    uint64_t job = tsbe_submit_navmesh_path(copy, from_x, from_z, to_x, to_z);
    free(copy);
    return (jlong)job;
}

JNIEXPORT jstring JNICALL
Java_sh_tsbe_fallback_NativeBridge_takeJson(JNIEnv *env, jclass type, jlong job) {
    (void)type;
    return take_utf(env, tsbe_take_json((uint64_t)job));
}

JNIEXPORT jstring JNICALL
Java_sh_tsbe_fallback_NativeBridge_waitJson(JNIEnv *env, jclass type, jlong job) {
    (void)type;
    return take_utf(env, tsbe_wait_json((uint64_t)job));
}

JNIEXPORT jstring JNICALL
Java_sh_tsbe_fallback_NativeBridge_runNow(JNIEnv *env, jclass type, jstring kind) {
    (void)type;
    char *copy = copy_utf(env, kind);
    if (copy == NULL) {
        return NULL;
    }
    jstring result = take_utf(env, tsbe_run_now(copy));
    free(copy);
    return result;
}
