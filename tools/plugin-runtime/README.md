# ARM64 compatibility probe

This test builds Box64 with its Winlator glibc profile on ARM64 and runs a
freestanding x86-64 Linux guest. A pass confirms the CPU translation layer
executes guest code and forwards its write and exit system calls.

The Wine runtime, Android app sandbox and Windows VST3 probe are separate
integration steps. The glibc executable uses its own Linux userspace and
cannot be loaded as an ordinary Android JNI library. The test does not alter
APK packaging or enable a plugin format in Winteria.
