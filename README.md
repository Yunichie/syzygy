# Syzygy

## Set up

Linux or macOS. Versions are pinned in the repo; install only these:

1. **Rust** via [rustup](https://rustup.rs). `rust-toolchain.toml` installs the right version and Android targets on first use. Then:
   ```sh
   cargo install cargo-ndk --version 4.1.2 --locked
   cargo install cargo-deny --locked
   ```
2. **JDK 21** (for example `pacman -S jdk21-openjdk`, `brew install openjdk@21`).
3. **Android SDK.** Android Studio installs it, or use the [command-line tools](https://developer.android.com/studio#command-line-tools-only) unpacked to `$ANDROID_HOME/cmdline-tools/latest`, then:
   ```sh
   sdkmanager --licenses
   sdkmanager "platform-tools" "platforms;android-37.2" "build-tools;36.1.0" "ndk;29.0.14206865"
   echo "sdk.dir=$ANDROID_HOME" > android/local.properties
   ```
   For an emulator: `sdkmanager emulator "system-images;android-36;default;x86_64"` and `avdmanager create avd -n syzygy-api36 -k "system-images;android-36;default;x86_64" -d pixel_6`. In `~/.android/avd/syzygy-api36.avd/config.ini`, set `hw.gpu.enabled=yes`; the app needs a GPU. Start it without a window (software GPU, offers both GLES 3.0 and Vulkan):
   ```sh
   $ANDROID_HOME/emulator/emulator -avd syzygy-api36 -no-window -no-audio -no-boot-anim -no-snapshot -gpu swiftshader_indirect
   ```
   With a desktop session, `-gpu host` uses the real graphics card instead.
4. **uv** ([install](https://docs.astral.sh/uv/getting-started/installation/)) for the pipeline.

## Build and check

```sh
# Core pack
cd pipeline
uv run python -m syzygy_pipeline build-core --cache build/cache --out build/assets/core.syzp

# Deep-sky pack
uv run python -m syzygy_pipeline build-deep-sky --cache build/cache --out build/assets/deep-sky.syzp

# Cities pack
uv run python -m syzygy_pipeline build-cities --cache build/cache --out build/assets/cities.syzp

# Faint star pack
uv run python -m syzygy_pipeline build-faint-stars --cache build/cache --out build/assets/faint-stars.syzp

# Asteroid pack
uv run python -m syzygy_pipeline build-asteroids --cache build/cache --out build/assets/asteroids.syzp

# Galaxy pack (optional; the first run reads REGALADE (11.6 GB) in 256 pieces and keeps about 230 MB)
uv run python -m syzygy_pipeline build-galaxies --cache build/cache --out build/assets/galaxies.syzp

# Satellite pack (never bundled: the app downloads it)
uv run python -m syzygy_pipeline build-satellites --cache build/cache --out build/satellites/satellites-1.syzp

# Cities
uv run python -m syzygy_pipeline cities --cache build/cache --out reference/cities.csv

# Asteroids
uv run python -m syzygy_pipeline asteroids --cache build/cache --out reference/asteroids.csv

# Star names
uv run python -m syzygy_pipeline names --cache build/cache --out reference/star-names.csv

# Star numbers
uv run python -m syzygy_pipeline star-numbers --cache build/cache --out reference/star-numbers.csv

# The Milky Way
uv run python -m syzygy_pipeline milky-way --cache build/cache --out reference/milky-way.webp

# App (builds the Rust engine for arm64-v8a and x86_64, generates Kotlin bindings)
cd android
./gradlew assembleDebug                 # app/build/outputs/apk/debug/
./gradlew installDebug                  # onto a connected device or emulator
./gradlew assembleRelease ktlintCheck lintDebug
./gradlew testDebugUnitTest
./device-tests.sh                       # needs a device or emulator; fails if fewer tests ran than are written
./device-tests.sh 2 14                  # runs the second of 14 parts with the APKs already built

# Engine
cd engine
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo deny check                         # advisories, yanked crates and the licence allowlist in deny.toml

# Pipeline
cd pipeline
uv sync
uv run ruff check .
uv run python -m unittest discover
```

The Rust library is rebuilt on every Gradle build (cargo skips the work when nothing changed). The Kotlin bindings in `app.syzygy.engine` are generated; change the Rust side, never the generated files.

## Satellites

The `satellites` workflow builds the satellite pack once a day and replaces the file in the release named `satellites`, from where the app downloads it. If an orbit list is missing, short, old or damaged, the job fails and yesterday's file stays. Start it by hand with *Run workflow* on the Actions page. GitHub stops scheduled jobs after 60 days without a commit; the same page turns them on again. CelesTrak allows one download of each list every two hours, so the build keeps them that long.

## License

Code: [MPL-2.0](LICENSE). Core pack: [CC BY-NC 4.0](https://creativecommons.org/licenses/by-nc/4.0/). Deep-sky pack: [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/), adapted from [OpenNGC](https://github.com/mattiaverga/OpenNGC) by Mattia Verga. Cities pack and `pipeline/reference/cities.csv`: [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), adapted from [GeoNames](https://www.geonames.org). The app credits the sources of all three. The star data comes from ESA's Gaia DR3, Hipparcos and Tycho-2 catalogues, which are CC BY-NC 3.0 IGO (credit: ESA, Gaia DPAC), so the core pack and any build that ships it are for non-commercial use only. The Milky Way picture, `pipeline/reference/milky-way.webp`, is drawn from Gaia DR3 and is CC BY-NC 4.0 too. Sun, Moon and planet positions are our own fit to JPL's DE440 (credit: NASA/JPL-Caltech). Time-zone places come from the IANA Time Zone Database, which is in the public domain. The constellation figures, names and boundaries are adapted from the IAU and Sky & Telescope charts and tables, which are CC BY 4.0. The Moon map is adapted from NASA's CGI Moon Kit (public domain), and the planet maps and Saturn's rings from [Solar System Scope](https://www.solarsystemscope.com/textures/), CC BY 4.0. Star names come from the IAU Catalog of Star Names (public domain) and Wikidata (CC0). The meteor shower values are cited from Jenniskens 1994 (A&A 287, 990) and Jenniskens et al. 2016 (Icarus 266, 331), which are not openly licensed. Satellite orbits come from the US Space Command through [Space-Track.org](https://www.space-track.org) and [CelesTrak](https://celestrak.org). Satellite sizes are adapted from J. McDowell's [GCAT](https://planet4589.org/space/gcat), CC BY 4.0, and `pipeline/reference/satellite-magnitudes.csv` names the source of every brightness.
