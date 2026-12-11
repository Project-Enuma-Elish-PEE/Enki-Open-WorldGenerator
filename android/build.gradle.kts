// Projeto Gradle do app Android do Enki.
// O código nativo vem do crate `enki` (cdylib) compilado com `cargo ndk`;
// o Gradle só empacota o .so e o AndroidManifest.
plugins {
    id("com.android.application") version "8.7.3" apply false
}
