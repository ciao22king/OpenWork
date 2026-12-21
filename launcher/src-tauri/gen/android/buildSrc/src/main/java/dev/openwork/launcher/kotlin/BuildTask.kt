import java.io.File
import javax.inject.Inject
import org.gradle.api.DefaultTask
import org.gradle.api.GradleException
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.TaskAction
import org.gradle.process.ExecOperations

abstract class BuildTask : DefaultTask() {
    @get:Inject
    abstract val execOperations: ExecOperations

    @Input
    var rootDirRel: String? = null
    @Input
    var projectDir: String? = null
    @Input
    var target: String? = null
    @Input
    var release: Boolean? = null
    @Input
    var fdroid: Boolean = false

    private data class AbiSpec(
        val triple: String,
        val abi: String,
        val clang: String,
        val envSuffix: String,
    )

    private fun specFor(target: String): AbiSpec = when (target) {
        "aarch64" -> AbiSpec(
            "aarch64-linux-android",
            "arm64-v8a",
            "aarch64-linux-android24-clang",
            "aarch64_linux_android",
        )
        "armv7" -> AbiSpec(
            "armv7-linux-androideabi",
            "armeabi-v7a",
            "armv7a-linux-androideabi24-clang",
            "armv7_linux_androideabi",
        )
        "i686" -> AbiSpec(
            "i686-linux-android",
            "x86",
            "i686-linux-android24-clang",
            "i686_linux_android",
        )
        "x86_64" -> AbiSpec(
            "x86_64-linux-android",
            "x86_64",
            "x86_64-linux-android24-clang",
            "x86_64_linux_android",
        )
        else -> throw GradleException("Unknown Android target: $target")
    }

    private fun hostTag(): String {
        val os = System.getProperty("os.name").lowercase()
        return when {
            os.contains("mac") || os.contains("darwin") -> "darwin-x86_64"
            os.contains("win") -> "windows-x86_64"
            else -> "linux-x86_64"
        }
    }

    private fun ndkDir(): File {
        val fromEnv = listOf("ANDROID_NDK_HOME", "ANDROID_NDK_ROOT", "ANDROID_NDK", "NDK")
            .mapNotNull { name -> System.getenv(name)?.takeIf { value -> value.isNotBlank() } }
        for (path in fromEnv) {
            val dir = File(path)
            if (dir.isDirectory) {
                return dir
            }
        }
        val sdk = System.getenv("ANDROID_HOME") ?: System.getenv("ANDROID_SDK_ROOT")
        if (!sdk.isNullOrBlank()) {
            val ndkRoot = File(sdk, "ndk")
            val versions = ndkRoot.listFiles { entry -> entry.isDirectory }
                ?.sortedByDescending { entry -> entry.name }
            if (!versions.isNullOrEmpty()) {
                return versions.first()
            }
        }
        throw GradleException(
            "Android NDK not found. Set ANDROID_NDK_HOME, ANDROID_NDK_ROOT or ANDROID_HOME.",
        )
    }

    @TaskAction
    fun assemble() {
        val rootDirRel = rootDirRel ?: throw GradleException("rootDirRel cannot be null")
        val target = target ?: throw GradleException("target cannot be null")
        val release = release ?: throw GradleException("release cannot be null")
        val spec = specFor(target)
        // rootDirRel points from the app module to launcher/src-tauri.
        val crateDir = File(projectDir ?: ".", rootDirRel).canonicalFile
        val ndk = ndkDir()
        val bin = File(ndk, "toolchains/llvm/prebuilt/${hostTag()}/bin")
        val clang = File(bin, spec.clang)
        if (!clang.isFile) {
            throw GradleException("Android clang not found: ${clang.path}")
        }
        val ar = File(bin, "llvm-ar")
        val upper = spec.envSuffix.uppercase()

        // Build the Tauri library directly with cargo. The Tauri CLI
        // android-studio-script needs a running `tauri android dev|build`
        // options server, which F-Droid does not start when it runs Gradle.
        execOperations.exec {
            workingDir(crateDir)
            executable("cargo")
            args("build", "--lib", "--target", spec.triple)
            if (release) {
                // Production mode: embed frontendDist and serve it over
                // the custom protocol. Without this feature Tauri runs
                // in development mode and the installed app tries to
                // reach the devUrl server (http://127.0.0.1:1420),
                // opening on a black screen. The feature is also the
                // crate default; pass it explicitly so a future default
                // change cannot silently break release APKs.
                args("--release", "--features", "custom-protocol")
            } else {
                // Debug builds are development builds: `tauri android
                // dev` serves the frontend from the devUrl server, so
                // the production custom protocol must stay off.
                args("--no-default-features")
            }
            environment("CC_${spec.envSuffix}", clang.path)
            environment("CC_$upper", clang.path)
            environment("AR_${spec.envSuffix}", ar.path)
            environment("AR_$upper", ar.path)
            environment("CC", clang.path)
            environment("AR", ar.path)
            environment("CARGO_TARGET_${upper}_LINKER", clang.path)
            if (fdroid) {
                environment("OW_FDROID", "1")
            } else {
                environment.remove("OW_FDROID")
            }
        }.assertNormalExitValue()

        val profile = if (release) "release" else "debug"
        val built = File(crateDir, "target/${spec.triple}/$profile/libopenwork_launcher_lib.so")
        if (!built.isFile) {
            throw GradleException("The Rust library was not built: ${built.path}")
        }
        val outDir = File(projectDir ?: ".", "src/main/jniLibs/${spec.abi}")
        outDir.mkdirs()
        built.copyTo(File(outDir, "libopenwork_launcher_lib.so"), overwrite = true)
    }
}
