cmake_minimum_required(VERSION 3.22)
project(WinteriaVst3Probe VERSION 0.1.0 LANGUAGES CXX)

if(NOT WIN32 OR NOT CMAKE_SIZEOF_VOID_P EQUAL 8)
    message(FATAL_ERROR "Build with a Windows x64 toolchain.")
endif()

include(FetchContent)
FetchContent_Declare(JUCE
    GIT_REPOSITORY https://github.com/juce-framework/JUCE.git
    GIT_TAG 8.0.8
    GIT_SHALLOW TRUE)
FetchContent_MakeAvailable(JUCE)

juce_add_console_app(winteria-vst3-probe PRODUCT_NAME "Winteria VST3 Probe")
target_sources(winteria-vst3-probe PRIVATE main.cpp)
target_compile_features(winteria-vst3-probe PRIVATE cxx_std_17)
target_compile_definitions(winteria-vst3-probe PRIVATE
    JUCE_PLUGINHOST_VST3=1 JUCE_WEB_BROWSER=0 JUCE_USE_CURL=0)
target_link_libraries(winteria-vst3-probe PRIVATE
    juce::juce_audio_processors juce::juce_audio_formats)
