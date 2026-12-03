# JNA + UniFFI: JNA reflects on Structure fields, callbacks and the generated bindings.
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { *; }
-keep class io.github.rockenrooster.cloudform.core.** { *; }
-dontwarn java.awt.**
-dontwarn com.sun.jna.**

# rustls-platform-verifier: Rust calls this Kotlin code through JNI, which R8 can't see.
-keep, includedescriptorclasses class org.rustls.platformverifier.** { *; }
# Called from Kotlin into Rust (cf-ffi: Java_io_github_rockenrooster_cloudform_TlsInit_init).
-keep class io.github.rockenrooster.cloudform.TlsInit { *; }

# Google Cast makes the options provider by name (manifest meta-data), with its no-argument constructor.
-keep class io.github.rockenrooster.cloudform.data.CastOptions { public <init>(); public <methods>; }
