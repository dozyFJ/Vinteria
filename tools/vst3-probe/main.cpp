#include <juce_audio_formats/juce_audio_formats.h>
#include <juce_audio_processors/juce_audio_processors.h>
#include <cmath>
#include <iostream>

namespace
{
constexpr double sampleRate = 48000.0;
constexpr int blockSize = 256;
constexpr int blockCount = 375;
constexpr int note = 60;

int fail(const juce::String& message)
{
    std::cerr << message << '\n';
    return 1;
}
}

int main(int argc, char** argv)
{
    if (argc != 3)
        return fail("Usage: winteria-vst3-probe <instrument.vst3> <output.wav>");

    const juce::ScopedJuceInitialiser_GUI juceRuntime;
    const auto cwd = juce::File::getCurrentWorkingDirectory();
    const auto bundle = cwd.getChildFile(juce::String::fromUTF8(argv[1]));
    const auto output = cwd.getChildFile(juce::String::fromUTF8(argv[2]));
    if (!bundle.exists())
        return fail("VST3 bundle not found");
    if (output.exists())
        return fail("Output WAV already exists");

    juce::AudioPluginFormatManager formats;
    auto* vst3 = new juce::VST3PluginFormat();
    formats.addFormat(vst3);
    juce::OwnedArray<juce::PluginDescription> descriptions;
    vst3->findAllTypesForFile(descriptions, bundle.getFullPathName());

    juce::PluginDescription* instrument = nullptr;
    for (auto* description : descriptions)
        if (description->isInstrument && description->name == "mda Piano")
            instrument = description;
    if (instrument == nullptr)
        return fail("mda Piano instrument class not found in this bundle");

    juce::String error;
    auto plugin = formats.createPluginInstance(*instrument, sampleRate, blockSize, error);
    if (!plugin)
        return fail("Could not instantiate mda Piano: " + error);

    plugin->setNonRealtime(true);
    plugin->prepareToPlay(sampleRate, blockSize);
    const int channels = plugin->getTotalNumOutputChannels();
    if (channels < 1 || channels > 2 || !plugin->acceptsMidi())
    {
        plugin->releaseResources();
        return fail("Expected a MIDI instrument with mono or stereo output");
    }

    juce::AudioBuffer<float> block(juce::jmax(channels, plugin->getTotalNumInputChannels()), blockSize);
    juce::AudioBuffer<float> recording(channels, blockCount * blockSize);
    juce::MidiBuffer midi;
    for (int i = 0; i < blockCount; ++i)
    {
        block.clear();
        midi.clear();
        if (i == 0)
            midi.addEvent(juce::MidiMessage::noteOn(1, note, juce::uint8(100)), 0);
        if (i == 187)
            midi.addEvent(juce::MidiMessage::noteOff(1, note), 0);
        plugin->processBlock(block, midi);
        for (int channel = 0; channel < channels; ++channel)
            recording.copyFrom(channel, i * blockSize, block, channel, 0, blockSize);
    }
    plugin->releaseResources();

    float peak = 0.0f;
    for (int channel = 0; channel < channels; ++channel)
        for (int i = 0; i < recording.getNumSamples(); ++i)
        {
            const float sample = recording.getSample(channel, i);
            if (!std::isfinite(sample))
                return fail("Plugin returned a non-finite sample");
            peak = juce::jmax(peak, std::abs(sample));
        }
    if (peak < 0.0001f)
        return fail("Plugin returned silence after MIDI note-on");

    std::unique_ptr<juce::OutputStream> stream = output.createOutputStream();
    if (!stream)
        return fail("Cannot open output WAV");
    juce::WavAudioFormat wav;
    std::unique_ptr<juce::AudioFormatWriter> writer(
        wav.createWriterFor(stream.get(), sampleRate, static_cast<unsigned int>(channels), 24, {}, 0));
    if (!writer)
        return fail("Cannot create WAV writer");
    stream.release(); // The writer owns the stream after successful creation.
    const bool written = writer->writeFromAudioSampleBuffer(recording, 0, recording.getNumSamples());
    writer.reset();
    if (!written)
    {
        output.deleteFile();
        return fail("Cannot write output WAV");
    }

    std::cout << "mda Piano: " << channels << " channels, peak " << peak << '\n';
    return 0;
}
