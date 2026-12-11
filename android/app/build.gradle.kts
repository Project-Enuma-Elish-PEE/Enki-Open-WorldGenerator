plugins {
    id("com.android.application")
}

android {
    namespace = "pw.enuma.enki"
    compileSdk = 35

    defaultConfig {
        applicationId = "pw.enuma.enki"
        minSdk = 24 // Vulkan via wgpu; NativeActivity
        targetSdk = 35
        versionCode = 1_01_01
        versionName = "1.1.1"

        ndk {
            // arm64 para aparelho, x86_64 para emulador
            abiFilters += listOf("arm64-v8a", "x86_64")
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

// ---------------------------------------------------------------------------
// Compila o crate `enki` para Android e copia libenki.so para jniLibs/.
// Requer: rustup target add aarch64-linux-android x86_64-linux-android,
//         cargo install cargo-ndk e ANDROID_NDK_HOME definido.
// ---------------------------------------------------------------------------
val abis = mapOf(
    "arm64-v8a" to "aarch64-linux-android",
    "x86_64" to "x86_64-linux-android",
)

val cargoNdk by tasks.registering(Exec::class) {
    workingDir = rootProject.projectDir.parentFile // raiz do repo enki
    val outDir = layout.projectDirectory.dir("src/main/jniLibs").asFile
    val cmd = mutableListOf("cargo", "ndk", "-o", outDir.absolutePath)
    abis.keys.forEach { cmd += listOf("-t", it) }
    // --lib: só a cdylib (o binário do desktop não existe no Android)
    cmd += listOf("build", "--release", "--lib", "--features", "render")
    commandLine(cmd)
}

tasks.named("preBuild") {
    dependsOn(cargoNdk)
}
