// SPDX-License-Identifier: AGPL-3.0-or-later
// FLint plugin. Copyright (C) 2026 The FLint authors.
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU Affero General Public License as published by the Free Software Foundation, either
// version 3 of the License, or (at your option) any later version. It is distributed WITHOUT
// ANY WARRANTY; see plugin/LICENSE for the full licence.

#pragma once

#include <JuceHeader.h>
#include "DaemonTypes.h"
#include <atomic>
#include <functional>
#include <memory>
#include <vector>

namespace flint
{

struct CapturedPreview
{
    juce::String filePath;
    std::vector<float> peaks; // Downsampled 0..1 waveform peaks (96 bins)
    double durationSecs = 0.0;
    float rmsDb = -100.0f;

    bool isValid() const { return filePath.isNotEmpty() && durationSecs > 0.05; }
};

/**
 * Real-time-safe, bar-synced audio capture engine.
 *
 * Audio thread (`pushAudioBlock`):
 *   - ZERO heap allocations, ZERO mutexes, ZERO disk I/O.
 *   - Uses `juce::AbstractFifo` + pre-allocated stereo ring buffer.
 *   - When Armed, waits for DAW playback and the next bar boundary (or starts
 *     immediately if no DAW playhead is present, e.g. Standalone mode).
 *
 * Background thread (`WriterThread`):
 *   - Drains the FIFO to a compressed FLAC file (falling back to WAV if needed).
 *   - Computes downsampled waveform peaks + integrated RMS loudness.
 */
class AudioCaptureEngine
{
public:
    enum class State : int
    {
        Idle = 0,
        Armed,
        Recording,
        Finalizing,
        Ready
    };

    AudioCaptureEngine();
    ~AudioCaptureEngine();

    /** Call from `prepareToPlay()` (non-realtime setup). */
    void prepare (double sampleRate, int maxBlockSize);

    /**
     * Arm capture.
     * @param barsToRecord  Number of bars to record (0 = record until DAW Stop or manual Stop).
     * @param waitForBarBoundary  If true and a valid DAW playhead is running, wait for the next bar 1.
     */
    void arm (int barsToRecord, bool waitForBarBoundary = true);

    /** Stop recording (finalizes file if recording, or cancels if still armed). */
    void stop();

    /** Discard any completed preview and return to Idle. */
    void clear();

    /** Real-time audio-thread entry point. Strictly lock-free and allocation-free. */
    void pushAudioBlock (const juce::AudioBuffer<float>& buffer,
                         bool hasPlayHead,
                         bool isPlaying,
                         double bpm,
                         int timeSigNum,
                         int timeSigDen,
                         int currentBar,
                         double currentBeat) noexcept;

    State getState() const noexcept { return static_cast<State> (state.load (std::memory_order_acquire)); }
    double getRecordedSeconds() const noexcept;
    int getTargetBars() const noexcept { return targetBars.load (std::memory_order_relaxed); }
    bool didOverflow() const noexcept { return fifoOverflowed.load (std::memory_order_relaxed); }

    std::optional<CapturedPreview> getCompletedPreview() const;

    /** Optional callback invoked on the JUCE Message Thread when a preview finishes encoding. */
    void setOnCaptureComplete (std::function<void (CapturedPreview)> cb);

private:
    class WriterThread : public juce::Thread
    {
    public:
        explicit WriterThread (AudioCaptureEngine& o) : juce::Thread ("FLintCaptureWriter"), owner (o) {}
        void run() override { owner.runWriterLoop(); }
    private:
        AudioCaptureEngine& owner;
    };

    void runWriterLoop();
    void startRecordingNow (double bpm, int timeSigNum, int timeSigDen, int startBar) noexcept;

    static constexpr int kRingCapacitySamples = 131072; // ~2.7s @ 48 kHz
    static constexpr int kMaxPreviewSeconds   = 240;    // 4-minute safety cap
    static constexpr int kPeakBins            = 96;

    juce::AbstractFifo fifo { kRingCapacitySamples };
    juce::AudioBuffer<float> ringBuffer { 2, kRingCapacitySamples };

    std::atomic<int> state { (int) State::Idle };
    std::atomic<double> currentSampleRate { 44100.0 };
    std::atomic<int> targetBars { 8 };
    std::atomic<bool> syncToBarBoundary { true };
    std::atomic<bool> stopRequested { false };
    std::atomic<bool> fifoOverflowed { false };

    // Audio-thread tracking fields (touched only by audio thread once Armed/Recording, reset on arm())
    int armedAtBar = -1;
    double lastBeatSeen = 1.0;
    bool wasPlayingWhileRecording = false;
    int64_t maxSamplesToRecord = 0;
    std::atomic<int64_t> samplesPushed { 0 };

    // Writer-thread & completed result
    mutable juce::CriticalSection resultLock;
    std::optional<CapturedPreview> completedPreview;
    std::function<void (CapturedPreview)> onCaptureComplete;

    std::shared_ptr<std::atomic<bool>> aliveFlag = std::make_shared<std::atomic<bool>> (true);
    WriterThread writerThread { *this };

    JUCE_DECLARE_NON_COPYABLE_WITH_LEAK_DETECTOR (AudioCaptureEngine)
};

} // namespace flint
