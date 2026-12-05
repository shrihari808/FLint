cmake_minimum_required(VERSION 3.22)

# macOS: one universal plugin (Apple Silicon + Intel), macOS 11+. These must be set before
# project() and are ignored on other platforms. Override on the command line if needed.
set(CMAKE_OSX_ARCHITECTURES "arm64;x86_64" CACHE STRING "macOS architectures")
set(CMAKE_OSX_DEPLOYMENT_TARGET "11.0" CACHE STRING "Minimum macOS version")

# One version for the whole project lives in ../VERSION (e.g. "0.3.0-beta.2"). CMake and JUCE
# need the numeric part; the full string is passed to the code as FLINT_VERSION_STRING.
file(STRINGS "${CMAKE_CURRENT_LIST_DIR}/../VERSION" FLINT_VERSION_FULL LIMIT_COUNT 1)
string(REGEX MATCH "^[0-9]+[.][0-9]+[.][0-9]+" FLINT_VERSION_NUMERIC "${FLINT_VERSION_FULL}")
if(NOT FLINT_VERSION_NUMERIC)
    message(FATAL_ERROR "VERSION must start with MAJOR.MINOR.PATCH, got '${FLINT_VERSION_FULL}'")
endif()

project(FLint VERSION ${FLINT_VERSION_NUMERIC} LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

# Locate JUCE: use a local JUCE_DIR checkout if present, otherwise fetch JUCE 8.0.12.
if(WIN32)
    set(_flint_default_juce "C:/JUCE")
else()
    set(_flint_default_juce "$ENV{HOME}/JUCE")
endif()
set(JUCE_DIR "${_flint_default_juce}" CACHE PATH "Path to local JUCE checkout")

if(EXISTS "${JUCE_DIR}/CMakeLists.txt")
    message(STATUS "FLint: Using local JUCE at ${JUCE_DIR}")
    add_subdirectory("${JUCE_DIR}" "${CMAKE_CURRENT_BINARY_DIR}/JUCE" EXCLUDE_FROM_ALL)
else()
    message(STATUS "FLint: Local JUCE not found at ${JUCE_DIR}; fetching JUCE 8.0.12 via FetchContent")
    include(FetchContent)
    FetchContent_Declare(
        JUCE
        GIT_REPOSITORY https://github.com/juce-framework/JUCE.git
        GIT_TAG        8.0.12
        GIT_SHALLOW    TRUE
    )
    FetchContent_MakeAvailable(JUCE)
endif()

# FL Studio on Windows hosts VST3; FL Studio for Mac hosts VST3 and Audio Units (AU).
set(FLINT_FORMATS VST3 Standalone)
if(APPLE)
    list(APPEND FLINT_FORMATS AU)
endif()

juce_add_plugin(FLint
    COMPANY_NAME                "FLint"
    IS_SYNTH                    FALSE
    NEEDS_MIDI_INPUT            FALSE
    NEEDS_MIDI_OUTPUT           FALSE
    IS_MIDI_EFFECT              FALSE
    EDITOR_WANTS_KEYBOARD_FOCUS TRUE
    COPY_PLUGIN_AFTER_BUILD     FALSE
    PLUGIN_MANUFACTURER_CODE    Flnt
    PLUGIN_CODE                 Flnt
    FORMATS                     ${FLINT_FORMATS}
    BUNDLE_ID                   dev.flint.FLint
    AU_MAIN_TYPE                kAudioUnitType_Effect
    PRODUCT_NAME                "FLint"
)

juce_generate_juce_header(FLint)

target_sources(FLint
    PRIVATE
        Source/AudioCaptureEngine.h
        Source/AudioCaptureEngine.cpp
        Source/AuditionPlayer.h
        Source/AuditionPlayer.cpp
        Source/ChoiceOverlay.h
        Source/DaemonTypes.h
        Source/DaemonClient.h
        Source/DaemonClient.cpp
        Source/FLintLookAndFeel.h
        Source/TimelineView.h
        Source/PluginProcessor.cpp
        Source/PluginProcessor.h
        Source/PluginEditor.cpp
        Source/PluginEditor.h
)

target_compile_definitions(FLint
    PUBLIC
        JUCE_WEB_BROWSER=0
        JUCE_USE_CURL=0
        JUCE_USE_FLAC=1
        JUCE_VST3_CAN_REPLACE_VST2=0
        FLINT_VERSION_STRING="${FLINT_VERSION_FULL}"
)

# Read and store the sources as UTF-8 on MSVC (otherwise the system code page is used). This
# is hygiene only: string literals must stay ASCII anyway (scripts/check_text.py, CI).
if(MSVC)
    target_compile_options(FLint PRIVATE /utf-8)
endif()

target_link_libraries(FLint
    PRIVATE
        juce::juce_audio_utils
        juce::juce_audio_processors
        juce::juce_gui_extra
    PUBLIC
        juce::juce_recommended_config_flags
        juce::juce_recommended_lto_flags
        juce::juce_recommended_warning_flags
)
