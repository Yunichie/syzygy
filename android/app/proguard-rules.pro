# Native bindings: UniFFI-generated Kotlin that calls the Rust engine through
# Java Native Access, which finds these classes and their members by reflection.
# The release build's code shrinker must keep them as they are.
-keep class com.sun.jna.** { *; }
-keep class * extends com.sun.jna.** { *; }
-keep class app.syzygy.engine.** { *; }
-dontwarn java.awt.**
