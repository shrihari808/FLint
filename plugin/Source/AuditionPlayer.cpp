// SPDX-License-Identifier: AGPL-3.0-or-later
// FLint plugin. Copyright (C) 2026 The FLint authors.
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU Affero General Public License as published by the Free Software Foundation, either
// version 3 of the License, or (at your option) any later version. It is distributed WITHOUT
// ANY WARRANTY; see plugin/LICENSE for the full licence.

#include "AuditionPlayer.h"
#include <algorithm>
#include <cmath>

namespace flint
{

namespace
{
constexpr float kTargetRmsDb = -14.0f;
constexpr float kMaxBoostDb  = 12.0f;
constexpr float kMaxCutDb    = -18.0f;
constexpr float kPeakCeiling = 0.944f; // -0.5 dBFS
}

AuditionPlayer::AuditionPlayer()
{
    loaderThread.startThread (juce::Thread::Priority::normal);
}

AuditionPlayer::~AuditionPlayer()
{
    playing.store (false, std::memory_order_release);
    loaderThread.signalThreadShouldExit();
    loaderThread.notify();
    loaderThread.stopThread (2500);
}

void AuditionPlayer::prepare (double sampleRate)
{
    if (sampleRate > 8000.0)
        hostSampleRate.store (sampleRate, std::memory_order_relaxed);
}

void AuditionPlayer::loadAndPlayFile (const juce::String& snapshotId,
                                      const juce::String& label,
                                      const juce::String& filePath,
                                      float startNormalizedPos)
{
    {
        const juce::ScopedLock sl (metaLock);
        ++requestGen;
        currentSnapshotId = snapshotId;
        currentLabel      = label;
        lastError.clear();
        pendingRequest = LoadRequest {
            snapshotId,
            label,
            filePath,
            juce::jlimit (0.0f, 0.99f, startNormalizedPos),
            requestGen
        };
    }

    loading.store (true, std::memory_order_release);
    loaderThread.notify();
}

void AuditionPlayer::seekNormalized (float normPos)
{
    const int slot = activeSlot.load (std::memory_order_acquire);
    if (slot < 0 || slot > 1)
        return;

    const int total = slots[slot].numSamples;
    if (total <= 0)
        return;

    const auto clamped = juce::jlimit (0.0f, 0.995f, normPos);
    playheadSample.store ((int64_t) ((double) clamped * (double) total), std::memory_order_relaxed);
}

void AuditionPlayer::togglePlayPause()
{
    const int slot = activeSlot.load (std::memory_order_acquire);
    if (slot < 0 || slot > 1 || slots[slot].numSamples <= 0)
        return;

    if (playing.load (std::memory_order_acquire))
    {
        playing.store (false, std::memory_order_release);
    }
    else
    {
        if (playheadSample.load (std::memory_order_relaxed) >= slots[slot].numSamples)
            playheadSample.store (0, std::memory_order_relaxed);
        playing.store (true, std::memory_order_release);
    }
}

void AuditionPlayer::stop()
{
    playing.store (false, std::memory_order_release);
    playheadSample.store (0, std::memory_order_relaxed);
}

void AuditionPlayer::duckProject (juce::AudioBuffer<float>& buffer, bool previewing) noexcept
{
    const float target = previewing ? 0.0f : 1.0f;
    if (! previewing && projectGain >= 0.9999f)
    {
        projectGain = 1.0f;
        return;
    }
    constexpr float kSmoothCoeff = 0.02f; // same click-free ramp as the preview gain
    const int numChannels = buffer.getNumChannels();
    for (int i = 0; i < buffer.getNumSamples(); ++i)
    {
        projectGain += (target - projectGain) * kSmoothCoeff;
        for (int ch = 0; ch < numChannels; ++ch)
            buffer.getWritePointer (ch)[i] *= projectGain;
    }
}

void AuditionPlayer::mixIntoOutput (juce::AudioBuffer<float>& buffer) noexcept
{
    const int numSamples  = buffer.getNumSamples();
    const int numChannels = buffer.getNumChannels();
    if (numSamples <= 0 || numChannels <= 0)
        return;

    const bool isPlayingNow = playing.load (std::memory_order_acquire);
    const int slot = activeSlot.load (std::memory_order_acquire);

    // A preview plays alone: with FL Studio playing, the project's own sound was mixed under
    // it and the versions could not be told apart (testing log #13).
    duckProject (buffer, isPlayingNow && slot >= 0 && slot <= 1);

    if (slot < 0 || slot > 1)
    {
        currentOutputGain = 0.0f;
        return;
    }

    // Signal the loader thread which slot we are reading.
    audioReadingSlot.store (slot, std::memory_order_seq_cst);
    // Re-check activeSlot in case it flipped just before our store.
    if (activeSlot.load (std::memory_order_acquire) != slot)
    {
        audioReadingSlot.store (-1, std::memory_order_release);
        return;
    }

    const auto& clip = slots[slot];
    const int total = clip.numSamples;
    if (total <= 0 || clip.buffer.getNumChannels() < 2)
    {
        audioReadingSlot.store (-1, std::memory_order_release);
        return;
    }

    const float targetGain = isPlayingNow
                                 ? (loudnessMatchEnabled.load (std::memory_order_relaxed)
                                        ? clip.matchedLinearGain
                                        : 1.0f)
                                 : 0.0f;

    if (! isPlayingNow && currentOutputGain < 1e-5f)
    {
        currentOutputGain = 0.0f;
        audioReadingSlot.store (-1, std::memory_order_release);
        return;
    }

    int64_t pos = playheadSample.load (std::memory_order_relaxed);
    const float* srcL = clip.buffer.getReadPointer (0);
    const float* srcR = clip.buffer.getReadPointer (1);
    float* dstL = buffer.getWritePointer (0);
    float* dstR = (numChannels > 1) ? buffer.getWritePointer (1) : nullptr;

    constexpr float kSmoothCoeff = 0.02f; // ~50-sample click-free ramp

    for (int i = 0; i < numSamples; ++i)
    {
        currentOutputGain += (targetGain - currentOutputGain) * kSmoothCoeff;

        if (pos >= 0 && pos < total)
        {
            const float l = srcL[pos] * currentOutputGain;
            const float r = srcR[pos] * currentOutputGain;
            dstL[i] += l;
            if (dstR != nullptr)
                dstR[i] += r;
            else
                dstL[i] += 0.5f * (r - l); // mono sum

            if (isPlayingNow)
                ++pos;
        }
        else if (isPlayingNow)
        {
            playing.store (false, std::memory_order_release);
            pos = 0;
            break;
        }
    }

    playheadSample.store (pos, std::memory_order_relaxed);
    audioReadingSlot.store (-1, std::memory_order_release);
}

AuditionPlayer::Status AuditionPlayer::getStatus() const
{
    Status s;
    s.loading         = loading.load (std::memory_order_acquire);
    s.playing         = playing.load (std::memory_order_acquire);
    s.loudnessMatched = loudnessMatchEnabled.load (std::memory_order_relaxed);

    {
        const juce::ScopedLock sl (metaLock);
        s.snapshotId = currentSnapshotId;
        s.label      = currentLabel;
        s.lastError  = lastError;
    }

    const int slot = activeSlot.load (std::memory_order_acquire);
    if (slot >= 0 && slot <= 1 && slots[slot].numSamples > 0)
    {
        const auto& clip = slots[slot];
        const auto pos   = playheadSample.load (std::memory_order_relaxed);
        s.durationSecs   = (clip.sampleRate > 0.0) ? ((double) clip.numSamples / clip.sampleRate) : 0.0;
        s.positionSecs   = (clip.sampleRate > 0.0) ? ((double) pos / clip.sampleRate) : 0.0;
        s.normalizedPos  = juce::jlimit (0.0f, 1.0f, (float) ((double) pos / (double) clip.numSamples));
        s.measuredRmsDb  = clip.measuredRmsDb;
        s.appliedGainDb  = s.loudnessMatched ? clip.matchedGainDb : 0.0f;
    }

    return s;
}

void AuditionPlayer::runLoaderLoop()
{
    juce::AudioFormatManager formatManager;
    formatManager.registerBasicFormats();

    while (! loaderThread.threadShouldExit())
    {
        std::optional<LoadRequest> req;
        {
            const juce::ScopedLock sl (metaLock);
            if (pendingRequest.has_value())
            {
                req = std::move (pendingRequest);
                pendingRequest.reset();
            }
        }

        if (! req.has_value())
        {
            loaderThread.wait (100);
            continue;
        }

        juce::File audioFile (req->filePath);
        std::unique_ptr<juce::AudioFormatReader> reader (formatManager.createReaderFor (audioFile));
        if (reader == nullptr || reader->lengthInSamples <= 0)
        {
            const juce::ScopedLock sl (metaLock);
            if (req->generation == requestGen)
            {
                lastError = "Could not decode audio preview file.";
                // The previous clip is still the one in the slot: label it as such again.
                currentSnapshotId = loadedSnapshotId;
                currentLabel      = loadedLabel;
            }
            loading.store (false, std::memory_order_release);
            continue;
        }

        // Cap decoded buffer to 5 minutes to stay memory-safe
        const int64_t maxSrcSamples = (int64_t) (reader->sampleRate * 300.0);
        const int srcLen = (int) juce::jmin (reader->lengthInSamples, maxSrcSamples);
        const int srcCh  = juce::jlimit (1, 2, (int) reader->numChannels);

        juce::AudioBuffer<float> rawBuf (2, srcLen);
        rawBuf.clear();
        reader->read (&rawBuf, 0, srcLen, 0, true, srcCh > 1);
        if (srcCh == 1)
            rawBuf.copyFrom (1, 0, rawBuf, 0, 0, srcLen);

        // Resample to host sample rate if needed
        const double targetSr = hostSampleRate.load (std::memory_order_relaxed);
        const double srcSr    = reader->sampleRate > 0.0 ? reader->sampleRate : targetSr;

        juce::AudioBuffer<float> finalBuf;
        int finalLen = srcLen;

        if (std::abs (srcSr - targetSr) > 1.0)
        {
            const double ratio = srcSr / targetSr;
            finalLen = juce::jmax (1, (int) std::llround ((double) srcLen / ratio));
            finalBuf.setSize (2, finalLen);
            juce::LagrangeInterpolator interpL, interpR;
            interpL.process (ratio, rawBuf.getReadPointer (0), finalBuf.getWritePointer (0), finalLen);
            interpR.process (ratio, rawBuf.getReadPointer (1), finalBuf.getWritePointer (1), finalLen);
        }
        else
        {
            finalBuf = std::move (rawBuf);
        }

        // Measure integrated RMS + peak for loudness-matched A/B playback
        double sumSq = 0.0;
        float maxPeak = 0.0f;
        const float* l = finalBuf.getReadPointer (0);
        const float* r = finalBuf.getReadPointer (1);
        for (int i = 0; i < finalLen; ++i)
        {
            const float sl = l[i];
            const float sr = r[i];
            maxPeak = juce::jmax (maxPeak, std::abs (sl), std::abs (sr));
            sumSq += 0.5 * ((double) sl * (double) sl + (double) sr * (double) sr);
        }

        const double rms = std::sqrt (sumSq / (double) juce::jmax (1, finalLen));
        const float rmsDb = (rms > 1e-6) ? (float) (20.0 * std::log10 (rms)) : -100.0f;

        float gainDb = 0.0f;
        if (rmsDb > -60.0f)
            gainDb = juce::jlimit (kMaxCutDb, kMaxBoostDb, kTargetRmsDb - rmsDb);

        float linearGain = juce::Decibels::decibelsToGain (gainDb);
        if (maxPeak > 1e-5f && maxPeak * linearGain > kPeakCeiling)
        {
            linearGain = kPeakCeiling / maxPeak;
            gainDb     = juce::Decibels::gainToDecibels (linearGain);
        }

        // Pick inactive slot and wait until the audio thread is not reading it
        const int curSlot  = activeSlot.load (std::memory_order_acquire);
        const int nextSlot = (curSlot == 0) ? 1 : 0;
        while (audioReadingSlot.load (std::memory_order_acquire) == nextSlot && ! loaderThread.threadShouldExit())
            juce::Thread::sleep (1);

        if (loaderThread.threadShouldExit())
            break;

        // If a newer request arrived while we decoded, skip publishing stale audio
        {
            const juce::ScopedLock sl (metaLock);
            if (req->generation != requestGen)
                continue;
            loadedSnapshotId = req->snapshotId;
            loadedLabel      = req->label;
        }

        slots[nextSlot].buffer            = std::move (finalBuf);
        slots[nextSlot].numSamples        = finalLen;
        slots[nextSlot].sampleRate        = targetSr;
        slots[nextSlot].measuredRmsDb     = rmsDb;
        slots[nextSlot].matchedLinearGain = linearGain;
        slots[nextSlot].matchedGainDb     = gainDb;

        const auto startSample = (int64_t) ((double) req->startNormalizedPos * (double) finalLen);
        playheadSample.store (juce::jlimit ((int64_t) 0, (int64_t) juce::jmax (0, finalLen - 1), startSample),
                              std::memory_order_relaxed);
        activeSlot.store (nextSlot, std::memory_order_release);
        playing.store (true, std::memory_order_release);
        loading.store (false, std::memory_order_release);
    }
}

} // namespace flint
