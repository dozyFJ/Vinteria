# Windows VST3 probe for Android compatibility testing

This Windows x64 console program loads mda Piano from a VST3 bundle, sends MIDI
note-on and note-off, and writes two seconds of rendered audio to a WAV file.
It fails if the instrument cannot load or produces silence or non-finite audio.
The Windows executable is intended to run inside Wine on the Android device.

Build with a Windows x64 C++ toolchain and CMake:

```powershell
cmake -S tools/vst3-probe -B build/vst3-probe -A x64
cmake --build build/vst3-probe --config Release
```

Copy the executable from `build/vst3-probe/winteria-vst3-probe_artefacts/Release`
and the Windows x64 mda VST3 bundle into the device's Wine environment. Run
from a Wine terminal and pass paths as seen by Wine:

```text
winteria-vst3-probe.exe "C:\path\to\mda-vst3.vst3" "C:\path\to\piano.wav"
```

A successful offline render establishes that the plugin can process MIDI on
the device. Live audio latency, the plugin editor and Winteria integration
require separate tests.
