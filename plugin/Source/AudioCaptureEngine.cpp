// SPDX-License-Identifier: AGPL-3.0-or-later
// FLint plugin. Copyright (C) 2026 The FLint authors.
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU Affero General Public License as published by the Free Software Foundation, either
// version 3 of the License, or (at your option) any later version. It is distributed WITHOUT
// ANY WARRANTY; see plugin/LICENSE for the full licence.

#include "AudioCaptureEngine.h"
#include <algorithm>
#include <cmath>

namespace flint
{

AudioCaptureEngine::AudioCaptureEngine()
{
    ringBuffer.clear();
    writerThread.startThread (juce::Thread::Priority::normal);
}

AudioCaptureEngine::~AudioCaptureEngine()
{
    aliveFlag->store (false);
    stopRequested.store (true, std::memory_order_release);
    writerThread.signalThreadShouldExit();
    writerThread.notify();
    writerThread.stopThread (3000);
}

void AudioCaptureEngine::prepare (double sampleRate, int /*maxBlockSize*/)
{
    if (sampleRate > 8000.0)
        currentSampleRate.store (sampleRate, std::memory_order_relaxed);
}

void AudioCaptureEngine::arm (int barsToRecord, bool waitForBarBoundary)
{
    // If already armed/recording, ignore until stopped.
    auto cur = getState();
    if (cur == State::Armed || cur == State::Recording || cur == State::Finalizing)
        return;

    fifo.reset();
    samplesPushed.store (0, std::memory_order_relaxed);
    fifoOverflowed.store (false, std::memory_order_relaxed);
    stopRequested.store (false, std::memory_order_relaxed);
    targetBars.store (juce::jmax (0, barsToRecord), std::memory_order_relaxed);
    syncToBarBoundary.store (waitForBarBoundary, std::memory_order_relaxed);

    armedAtBar = -1;
    lastBeatSeen = 1.0;
    wasPlayingWhileRecording = false;
    maxSamplesToRecord = 0;

    {
        // "Re-record" replaces an unpushed preview: delete its file too, or every re-record
        // would leave one behind in the previews folder.
        const juce::ScopedLock sl (resultLock);
        if (completedPreview.has_value())
        {
            juce::File (completedPreview->filePath).deleteFile();
            completedPreview.reset();
        }
    }

    state.store ((int) State::Armed, std::memory_order_release);
    writerThread.notify();
}

void AudioCaptureEngine::stop()
{
    auto cur = getState();
    if (cur == State::Armed)
    {
        state.store ((int) State::Idle, std::memory_order_release);
        writerThread.notify();
    }
    else if (cur == State::Recording)
    {
        stopRequested.store (true, std::memory_order_release);
    }
}

void AudioCaptureEngine::clear()
{
    stop();
    {
        const juce::ScopedLock sl (resultLock);
        if (completedPreview.has_value())
        {
            juce::File (completedPreview->filePath).deleteFile();
            completedPreview.reset();
        }
    }
    if (getState() == State::Ready)
        state.store ((int) State::Idle, std::memory_order_release);
}

double AudioCaptureEngine::getRecordedSeconds() const noexcept
{
    auto sr = currentSampleRate.load (std::memory_order_relaxed);
    if (sr <= 0.0)
        return 0.0;
    return (double) samplesPushed.load (std::memory_order_relaxed) / sr;
}

std::optional<CapturedPreview> AudioCaptureEngine::getCompletedPreview() const
{
    const juce::ScopedLock sl (resultLock);
    return completedPreview;
}

void AudioCaptureEngine::setOnCaptureComplete (std::function<void (CapturedPreview)> cb)
{
    const juce::ScopedLock sl (resultLock);
    onCaptureComplete = std::move (cb);
}

void AudioCaptureEngine::startRecordingNow (double bpm, int timeSigNum, int timeSigDen, int /*startBar*/) noexcept
{
    const double sr = currentSampleRate.load (std::memory_order_relaxed);
    const int bars = targetBars.load (std::memory_order_relaxed);
    const int64_t safetyMax = (int64_t) (sr * (double) kMaxPreviewSeconds);

    if (bars > 0 && bpm > 20.0 && timeSigNum > 0 && timeSigDen > 0)
    {
        const double quartersPerBar = (double) timeSigNum * (4.0 / (double) timeSigDen);
        const double secsPerBar     = (60.0 / bpm) * quartersPerBar;
        const int64_t exactSamples  = (int64_t) std::llround (secsPerBar * (double) bars * sr);
        maxSamplesToRecord = juce::jlimit ((int64_t) sr, safetyMax, exactSamples);
    }
    else
    {
        maxSamplesToRecord = safetyMax;
    }

    wasPlayingWhileRecording = false;
    samplesPushed.store (0, std::memory_order_relaxed);
    state.store ((int) State::Recording, std::memory_order_release);
}

void AudioCaptureEngine::pushAudioBlock (const juce::AudioBuffer<float>& buffer,
                                         bool hasPlayHead,
                                         bool isPlaying,
                                         double bpm,
                                         int timeSigNum,
                                         int timeSigDen,
                                         int currentBar,
                                         double currentBeat) noexcept
{
    auto cur = static_cast<State> (state.load (std::memory_order_acquire));
    if (cur != State::Armed && cur != State::Recording)
        return;

    const int numSamples  = buffer.getNumSamples();
    const int numChannels = buffer.getNumChannels();
    if (numSamples <= 0 || numChannels <= 0)
        return;

    if (cur == State::Armed)
    {
        if (! hasPlayHead || ! syncToBarBoundary.load (std::memory_order_relaxed))
        {
            startRecordingNow (bpm > 20.0 ? bpm : 120.0, timeSigNum, timeSigDen, currentBar);
            cur = State::Recording;
        }
        else if (isPlaying)
        {
            if (armedAtBar < 0)
            {
                armedAtBar   = currentBar;
                lastBeatSeen = currentBeat;
                // If user hit play right on bar start (beat ~ 1.0), start immediately!
                if (currentBeat <= 1.08)
                {
                    startRecordingNow (bpm, timeSigNum, timeSigDen, currentBar);
                    wasPlayingWhileRecording = true;
                    cur = State::Recording;
                }
            }
            else
            {
                const bool barChanged  = (currentBar != armedAtBar);
                const bool beatWrapped = (currentBeat < lastBeatSeen - 0.5);
                lastBeatSeen = currentBeat;
                if (barChanged || beatWrapped)
                {
                    startRecordingNow (bpm, timeSigNum, timeSigDen, currentBar);
                    wasPlayingWhileRecording = true;
                    cur = State::Recording;
                }
            }
        }
        else
        {
            armedAtBar = -1;
        }

        if (cur != State::Recording)
            return;
    }

    // Recording state
    if (isPlaying)
        wasPlayingWhileRecording = true;

    const bool dawStopped = hasPlayHead && wasPlayingWhileRecording && ! isPlaying;
    const bool userStopped = stopRequested.load (std::memory_order_acquire);

    const int64_t already = samplesPushed.load (std::memory_order_relaxed);
    const int64_t remaining = maxSamplesToRecord - already;

    int toWrite = (dawStopped || userStopped) ? 0 : (int) juce::jmin ((int64_t) numSamples, juce::jmax ((int64_t) 0, remaining));

    if (toWrite > 0)
    {
        const int freeSpace = fifo.getFreeSpace();
        if (freeSpace < toWrite)
        {
            fifoOverflowed.store (true, std::memory_order_relaxed);
            toWrite = freeSpace;
        }

        if (toWrite > 0)
        {
            const auto scope = fifo.write (toWrite);
            const float* inL = buffer.getReadPointer (0);
            const float* inR = buffer.getReadPointer (numChannels > 1 ? 1 : 0);

            if (scope.blockSize1 > 0)
            {
                ringBuffer.copyFrom (0, scope.startIndex1, inL, scope.blockSize1);
                ringBuffer.copyFrom (1, scope.startIndex1, inR, scope.blockSize1);
            }
            if (scope.blockSize2 > 0)
            {
                ringBuffer.copyFrom (0, scope.startIndex2, inL + scope.blockSize1, scope.blockSize2);
                ringBuffer.copyFrom (1, scope.startIndex2, inR + scope.blockSize1, scope.blockSize2);
            }
            samplesPushed.store (already + toWrite, std::memory_order_relaxed);
        }
    }

    if (dawStopped || userStopped || (already + toWrite >= maxSamplesToRecord))
    {
        state.store ((int) State::Finalizing, std::memory_order_release);
    }
}

void AudioCaptureEngine::runWriterLoop()
{
    juce::AudioBuffer<float> drainBuf (2, 4096);
    std::unique_ptr<juce::AudioFormatWriter> writer;
    juce::File currentFile;
    std::vector<float> blockPeaks;
    double sumSquares = 0.0;
    int64_t totalWritten = 0;
    double activeSr = 44100.0;

    auto openNewWriter = [&]()
    {
        activeSr = currentSampleRate.load (std::memory_order_relaxed);
        auto dir = getDaemonDataDir().getChildFile ("previews");
        dir.createDirectory();
        auto stamp = juce::String (juce::Time::currentTimeMillis());

        // Prefer lossless compressed FLAC (built into juce_audio_formats), fallback to WAV.
        juce::FlacAudioFormat flac;
        currentFile = dir.getChildFile ("preview_" + stamp + ".flac");
        if (std::unique_ptr<juce::OutputStream> stream = currentFile.createOutputStream())
        {
            auto opts = juce::AudioFormatWriterOptions()
                            .withSampleRate (activeSr)
                            .withNumChannels (2)
                            .withBitsPerSample (16)
                            .withQualityOptionIndex (5);
            writer = flac.createWriterFor (stream, opts);
        }

        if (writer == nullptr)
        {
            currentFile.deleteFile();
            juce::WavAudioFormat wav;
            currentFile = dir.getChildFile ("preview_" + stamp + ".wav");
            if (std::unique_ptr<juce::OutputStream> stream = currentFile.createOutputStream())
            {
                auto opts = juce::AudioFormatWriterOptions()
                                .withSampleRate (activeSr)
                                .withNumChannels (2)
                                .withBitsPerSample (16);
                writer = wav.createWriterFor (stream, opts);
            }
        }

        blockPeaks.clear();
        blockPeaks.reserve (2048);
        sumSquares   = 0.0;
        totalWritten = 0;
    };

    auto drainAvailable = [&]() -> bool
    {
        const int ready = fifo.getNumReady();
        if (ready <= 0)
            return false;

        if (writer == nullptr)
            openNewWriter();

        const int chunk = juce::jmin (ready, drainBuf.getNumSamples());
        const auto scope = fifo.read (chunk);

        if (scope.blockSize1 > 0)
        {
            drainBuf.copyFrom (0, 0, ringBuffer, 0, scope.startIndex1, scope.blockSize1);
            drainBuf.copyFrom (1, 0, ringBuffer, 1, scope.startIndex1, scope.blockSize1);
        }
        if (scope.blockSize2 > 0)
        {
            drainBuf.copyFrom (0, scope.blockSize1, ringBuffer, 0, scope.startIndex2, scope.blockSize2);
            drainBuf.copyFrom (1, scope.blockSize1, ringBuffer, 1, scope.startIndex2, scope.blockSize2);
        }

        if (writer != nullptr)
            writer->writeFromAudioSampleBuffer (drainBuf, 0, chunk);

        // Track block peaks (every 512 samples) + integrated RMS
        const float* l = drainBuf.getReadPointer (0);
        const float* r = drainBuf.getReadPointer (1);
        for (int offset = 0; offset < chunk; offset += 512)
        {
            const int n = juce::jmin (512, chunk - offset);
            float peak = 0.0f;
            for (int i = 0; i < n; ++i)
            {
                const float sl = l[offset + i];
                const float sr = r[offset + i];
                peak = juce::jmax (peak, std::abs (sl), std::abs (sr));
                sumSquares += 0.5 * ((double) sl * (double) sl + (double) sr * (double) sr);
            }
            blockPeaks.push_back (juce::jlimit (0.0f, 1.0f, peak));
        }

        totalWritten += chunk;
        return true;
    };

    auto finalizeCapture = [&]()
    {
        while (drainAvailable()) {}
        writer.reset(); // Flushes & closes file

        if (totalWritten <= 0 || ! currentFile.existsAsFile())
        {
            currentFile.deleteFile();
            state.store ((int) State::Idle, std::memory_order_release);
            return;
        }

        CapturedPreview result;
        result.filePath     = currentFile.getFullPathName();
        result.durationSecs = (activeSr > 0.0) ? ((double) totalWritten / activeSr) : 0.0;

        const double rms = std::sqrt (sumSquares / (double) juce::jmax ((int64_t) 1, totalWritten));
        result.rmsDb = (rms > 1e-6) ? (float) (20.0 * std::log10 (rms)) : -100.0f;

        // Downsample blockPeaks -> kPeakBins normalized floats
        result.peaks.assign ((size_t) kPeakBins, 0.0f);
        if (! blockPeaks.empty())
        {
            for (int b = 0; b < kPeakBins; ++b)
            {
                size_t start = (size_t) ((int64_t) b * (int64_t) blockPeaks.size() / kPeakBins);
                size_t end   = (size_t) ((int64_t) (b + 1) * (int64_t) blockPeaks.size() / kPeakBins);
                if (end <= start)
                    end = std::min (blockPeaks.size(), start + 1);
                float mx = 0.0f;
                for (size_t k = start; k < end; ++k)
                    mx = std::max (mx, blockPeaks[k]);
                result.peaks[(size_t) b] = mx;
            }
        }

        std::function<void (CapturedPreview)> cb;
        {
            const juce::ScopedLock sl (resultLock);
            completedPreview = result;
            cb = onCaptureComplete;
        }

        state.store ((int) State::Ready, std::memory_order_release);

        if (cb)
        {
            auto alive = aliveFlag;
            juce::MessageManager::callAsync ([alive, cb = std::move (cb), result = std::move (result)]() mutable
            {
                if (alive->load())
                    cb (std::move (result));
            });
        }
    };

    while (! writerThread.threadShouldExit())
    {
        auto cur = getState();
        if (cur == State::Recording)
        {
            if (! drainAvailable())
                writerThread.wait (20);
        }
        else if (cur == State::Finalizing)
        {
            finalizeCapture();
        }
        else
        {
            if (writer != nullptr)
            {
                writer.reset();
                currentFile.deleteFile();
            }
            writerThread.wait (100);
        }
    }

    writer.reset();
}

} // namespace flint
