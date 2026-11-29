# JNA + UniFFI: JNA reflects on Structure fields, callbacks and the generated bindings.
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { *; }
-keep class io.github.rockenrooster.cloudform.core.** { *; }
-dontwarn java.awt.**
-dontwarn com.sun.jna.**
