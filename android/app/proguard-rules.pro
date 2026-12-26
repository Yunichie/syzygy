-keep class
    com.sun.jna.Callback,
    com.sun.jna.Callback$UncaughtExceptionHandler,
    com.sun.jna.CallbackReference,
    com.sun.jna.CallbackReference$AttachOptions,
    com.sun.jna.FromNativeConverter,
    com.sun.jna.IntegerType,
    com.sun.jna.JNIEnv,
    com.sun.jna.LastErrorException,
    com.sun.jna.Native,
    com.sun.jna.Native$ffi_callback,
    com.sun.jna.NativeMapped,
    com.sun.jna.Pointer,
    com.sun.jna.PointerType,
    com.sun.jna.Structure,
    com.sun.jna.Structure$ByValue,
    com.sun.jna.Structure$FFIType$FFITypes,
    com.sun.jna.WString { *; }
-keepnames class com.sun.jna.**
-keep,allowobfuscation,allowshrinking class * extends com.sun.jna.Structure
-keepclassmembers class * extends com.sun.jna.Structure {
    <fields>;
    <init>();
}
-keepclassmembers class * implements com.sun.jna.NativeMapped { <init>(); }
-keepclassmembers interface * extends com.sun.jna.Callback { <methods>; }
-processkotlinnullchecks remove_message
-dontwarn java.awt.**
