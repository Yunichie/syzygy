import javax.inject.Inject

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.ktlint)
}

android {
    namespace = "app.syzygy"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }
    ndkVersion = libs.versions.ndk.get()

    defaultConfig {
        applicationId = "app.syzygy"
        minSdk = 29
        targetSdk = 37
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "app.syzygy.OfflineRunner"
        ndk { abiFilters += providers.gradleProperty("abi").orNull?.let(::listOf) ?: listOf("arm64-v8a", "x86_64") }
    }

    buildTypes {
        release {
            signingConfig = signingConfigs.getByName("debug")
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }

    androidResources { noCompress += listOf("core.syzp", "deep-sky.syzp", "faint-stars.syzp", "asteroids.syzp", "galaxies.syzp") }

    sourceSets.named("androidTest") { assets.directories += "../../engine/skydata/tests/data" }

    packaging {
        jniLibs.useLegacyPackaging = true
        resources.excludes +=
            listOf("DebugProbesKt.bin", "kotlin/**", "META-INF/LGPL2.1", "META-INF/*.version", "META-INF/androidx/**/LICENSE.txt")
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.material3)
    implementation(libs.compose.ui.tooling.preview)
    implementation(libs.activity.compose)
    implementation(libs.jna) { artifact { type = "aar" } }
    debugImplementation(libs.compose.ui.tooling)
    testImplementation(libs.junit)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.junit)
}

ktlint {
    filter { exclude { it.file.path.contains("/build/") } }
}

private val rustWorkspace = rootProject.layout.projectDirectory.dir("../engine")
private val packAssets = rootProject.layout.projectDirectory.dir("../pipeline/build/assets")

val checkPacks =
    tasks.register("checkPacks") {
        val packs = listOf("core", "deep-sky", "cities", "faint-stars", "asteroids").associateWith { packAssets.file("$it.syzp").asFile }
        val goldenPacks = providers.gradleProperty("goldenPacks").isPresent
        doLast {
            for ((name, file) in packs) {
                check(file.isFile) {
                    "$name.syzp is missing: run \"cd pipeline && uv run python -m syzygy_pipeline build-$name " +
                        "--cache build/cache --out build/assets/$name.syzp\""
                }
            }
            check(goldenPacks || packs.getValue("faint-stars").length() > 20_000_000) {
                "faint-stars.syzp is a small test pack: build the real one, or pass -PgoldenPacks to test without it"
            }
        }
    }

tasks.named("preBuild") { dependsOn(checkPacks) }

val checkGalaxies =
    tasks.register("checkGalaxies") {
        val galaxies = packAssets.file("galaxies.syzp").asFile
        val allowed = providers.gradleProperty("galaxiesAllowed").isPresent
        doLast {
            check(allowed || !galaxies.exists()) {
                "galaxies.syzp may not be released until the authors of REGALADE agree: move it away, " +
                    "or pass -PgalaxiesAllowed for a build that stays on your own devices"
            }
        }
    }

abstract class CargoNdkBuild : DefaultTask() {
    @get:Internal abstract val workspaceDir: DirectoryProperty

    @get:Internal abstract val ndkDir: DirectoryProperty

    @get:Input abstract val abis: ListProperty<String>

    @get:Input abstract val minSdk: Property<Int>

    @get:Input abstract val release: Property<Boolean>

    @get:OutputDirectory abstract val outputDir: DirectoryProperty

    @get:Inject abstract val execOperations: ExecOperations

    init {
        outputs.upToDateWhen { false }
    }

    @TaskAction
    fun build() {
        val targets = abis.get().flatMap { listOf("-t", it) }
        val profile = if (release.get()) listOf("--release") else emptyList()
        execOperations.exec {
            workingDir = workspaceDir.get().asFile
            environment("ANDROID_NDK_HOME", ndkDir.get().asFile.path)
            commandLine(
                listOf("cargo", "ndk") + targets +
                    listOf("--platform", minSdk.get().toString(), "-o", outputDir.get().asFile.path) +
                    listOf("build", "-p", "bind-uniffi") + profile,
            )
        }
    }
}

abstract class UniffiKotlinBindings : DefaultTask() {
    @get:Internal abstract val workspaceDir: DirectoryProperty

    @get:InputFile abstract val library: RegularFileProperty

    @get:OutputDirectory abstract val outputDir: DirectoryProperty

    @get:Inject abstract val execOperations: ExecOperations

    @TaskAction
    fun generate() {
        outputDir.get().asFile.deleteRecursively()
        execOperations.exec {
            workingDir = workspaceDir.get().asFile
            commandLine(
                listOf("cargo", "run", "--quiet", "-p", "uniffi-bindgen", "--", "generate") +
                    listOf("--library", library.get().asFile.path, "--language", "kotlin") +
                    listOf("--no-format", "--out-dir", outputDir.get().asFile.path),
            )
        }
    }
}

androidComponents {
    onVariants { variant ->
        val name = variant.name.replaceFirstChar(Char::uppercase)
        val cargo =
            tasks.register<CargoNdkBuild>("cargoNdkBuild$name") {
                dependsOn(checkPacks)
                if (variant.buildType == "release") dependsOn(checkGalaxies)
                workspaceDir.set(rustWorkspace)
                ndkDir.set(androidComponents.sdkComponents.ndkDirectory)
                abis.set(android.defaultConfig.ndk.abiFilters)
                minSdk.set(variant.minSdk.apiLevel)
                release.set(variant.buildType == "release")
            }
        val bindings =
            tasks.register<UniffiKotlinBindings>("uniffiBindings$name") {
                workspaceDir.set(rustWorkspace)
                library.set(cargo.flatMap { it.outputDir.file("${it.abis.get().first()}/libsyzygy.so") })
            }
        variant.sources.assets?.addStaticSourceDirectory(packAssets.asFile.path)
        variant.sources.jniLibs?.addGeneratedSourceDirectory(cargo, CargoNdkBuild::outputDir)
        variant.sources.kotlin?.addGeneratedSourceDirectory(bindings, UniffiKotlinBindings::outputDir)
    }
}
