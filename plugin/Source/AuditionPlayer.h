// SPDX-License-Identifier: AGPL-3.0-or-later
// FLint plugin. Copyright (C) 2026 The FLint authors.
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU Affero General Public License as published by the Free Software Foundation, either
// version 3 of the License, or (at your option) any later version. It is distributed WITHOUT
// ANY WARRANTY; see plugin/LICENSE for the full licence.

#pragma once

#include <JuceHeader.h>
#include <atomic>
#include <functional>
#include <memory>

namespace flint
{

/**
 * Lock-free, loudness-matched A/B audio preview player.
 *
 * Background loader thread decodes FLAC/WAV files, resamples to the host sample rate,
 * measures integrated RMS loudness, and computes a loudness-matching gain targeting -14 dBFS
 * (capped so peaks never exceed -0.5 dBFS).
 *
 * Audio thread (`mixIntoOutput`) performs ZERO locks, ZERO allocations, and ZERO disk I/O.
 */
class AuditionPlayer
{
public:
    struct Status
    {
        bool loading = false;
        bool playing = false;
        bool loudnessMatched = true;
        juce::String snapshotId;
        juce::String label;
        double positionSecs = 0.0;
        double durationSecs = 0.0;
        float normalizedPos = 0.0f;
        float measuredRmsDb = -100.0f;
        float appliedGainDb = 0.0f;
        juce::String lastError;
    };

    AuditionPlayer();
    ~AuditionPlayer();

    void prepare (double sampleRate);

    /** Decodes `filePath` on a background thread and begins playback at `startNormalizedPos` (0..1). */
    void loadAndPlayFile (const juce::String& snapshotId,
                          const juce::String& label,
                          const juce::String& filePath,
                          float startNormalizedPos = 0.0f);

    void seekNormalized (float normPos);
    void togglePlayPause();
    void stop();

    void setLoudnessMatchEnabled (bool enabled) noexcept
    {
        loudnessMatchEnabled.store (enabled, std::memory_order_relaxed);
    }
    bool isLoudnessMatchEnabled() const noexcept
    {
        return loudnessMatchEnabled.load (std::memory_order_relaxed);
    }

    /** Real-time audio-thread entry point. Strictly lock-free and allocation-free. */
    void mixIntoOutput (juce::AudioBuffer<float>& buffer) noexcept;

    Status getStatus() const;

private:
    struct ClipSlot
    {
        juce::AudioBuffer<float> buffer;
        int numSamples = 0;
        double sampleRate = 44100.0;
        float measuredRmsDb = -100.0f;
        float matchedLinearGain = 1.0f;
        float matchedGainDb = 0.0f;
    };

    struct LoadRequest
    {
        juce::String snapshotId;
        juce::String label;
        juce::String filePath;
        float startNormalizedPos = 0.0f;
        uint64_t generation = 0;
    };

    class LoaderThread : public juce::Thread
    {
    public:
        explicit LoaderThread (AuditionPlayer& o) : juce::Thread ("FLintAuditionLoader"), owner (o) {}
        void run() override { owner.runLoaderLoop(); }
    private:
        AuditionPlayer& owner;
    };

    void runLoaderLoop();

    ClipSlot slots[2];
    std::atomic<int> activeSlot { -1 };
    std::atomic<int> audioReadingSlot { -1 };

    std::atomic<int64_t> playheadSample { 0 };
    std::atomic<bool> playing { false };
    std::atomic<bool> loading { false };
    std::atomic<bool> loudnessMatchEnabled { true };
    std::atomic<double> hostSampleRate { 44100.0 };

    // Smoothed linear gain on audio thread to prevent clicks on start/stop/toggle
    float currentOutputGain = 0.0f;
    // Smoothed level of the project's own sound (1 = untouched, 0 = muted while previewing).
    float projectGain = 1.0f;

    void duckProject (juce::AudioBuffer<float>& buffer, bool previewing) noexcept;

    mutable juce::CriticalSection metaLock;
    juce::String currentSnapshotId;   // requested (may still be loading)
    juce::String currentLabel;
    juce::String loadedSnapshotId;    // the clip actually in the active slot
    juce::String loadedLabel;
    juce::String lastError;
    uint64_t requestGen = 0;
    std::optional<LoadRequest> pendingRequest;

    LoaderThread loaderThread { *this };

    JUCE_DECLARE_NON_COPYABLE_WITH_LEAK_DETECTOR (AuditionPlayer)
};

} // namespace flint
