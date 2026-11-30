// SPDX-License-Identifier: AGPL-3.0-or-later
// FLint plugin. Copyright (C) 2026 The FLint authors.
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU Affero General Public License as published by the Free Software Foundation, either
// version 3 of the License, or (at your option) any later version. It is distributed WITHOUT
// ANY WARRANTY; see plugin/LICENSE for the full licence.

#pragma once

#include <JuceHeader.h>
#include "DaemonClient.h"
#include "AudioCaptureEngine.h"
#include "AuditionPlayer.h"
#include <atomic>
#include <optional>

class FLintAudioProcessor  : public juce::AudioProcessor,
                             public juce::ChangeBroadcaster
{
public:
    enum class PluginRole
    {
        Master = 0,
        Track  = 1
    };

    struct TransportSnapshot
    {
        double bpm = 120.0;
        int timeSigNum = 4;
        int timeSigDen = 4;
        int bar = 1;
        double beat = 1.0;
        double ppqPosition = 0.0;
        bool isPlaying = false;
        bool hasValidPosition = false;
    };

    FLintAudioProcessor();
    ~FLintAudioProcessor() override;

    //==============================================================================
    void prepareToPlay (double sampleRate, int samplesPerBlock) override;
    void releaseResources() override;

   #ifndef JucePlugin_PreferredChannelConfigurations
    bool isBusesLayoutSupported (const BusesLayout& layouts) const override;
   #endif

    void processBlock (juce::AudioBuffer<float>&, juce::MidiBuffer&) override;

    //==============================================================================
    juce::AudioProcessorEditor* createEditor() override;
    bool hasEditor() const override;

    //==============================================================================
    const juce::String getName() const override;

    bool acceptsMidi() const override;
    bool producesMidi() const override;
    bool isMidiEffect() const override;
    double getTailLengthSeconds() const override;

    //==============================================================================
    int getNumPrograms() override;
    int getCurrentProgram() override;
    void setCurrentProgram (int index) override;
    const juce::String getProgramName (int index) override;
    void changeProgramName (int index, const juce::String& newName) override;

    //==============================================================================
    void getStateInformation (juce::MemoryBlock& destData) override;
    void setStateInformation (const void* data, int sizeInBytes) override;

    //==============================================================================
    // FLint state, transport & shared daemon client

    flint::DaemonClient& getDaemonClient() { return *daemonClient; }
    flint::AudioCaptureEngine& getCaptureEngine() { return captureEngine; }
    flint::AuditionPlayer& getAuditionPlayer() { return auditionPlayer; }
    TransportSnapshot getTransportSnapshot() const;

    PluginRole getPluginRole() const;
    void setPluginRole (PluginRole role);

    juce::String getBindingId() const;
    std::optional<flint::LocalBinding> getLocalBinding() const;

    /** True when the .flp carried a binding ID from another machine that isn't bound locally. */
    bool isForeignBinding() const;

    /** Creates or updates a local binding (generates a random bindingId if none exists yet). */
    void bindSession (const juce::String& sessionId,
                      const juce::String& flpPath,
                      const juce::String& pullOutDir = {});

    void updateBoundFlpPath (const juce::String& flpPath);
    void unbindSession();

private:
    struct TransportAtomics
    {
        std::atomic<double> bpm { 120.0 };
        std::atomic<int> timeSigNum { 4 };
        std::atomic<int> timeSigDen { 4 };
        std::atomic<int> bar { 1 };
        std::atomic<double> beat { 1.0 };
        std::atomic<double> ppqPosition { 0.0 };
        std::atomic<bool> isPlaying { false };
        std::atomic<bool> hasValidPosition { false };
    };

    TransportAtomics transport;

    mutable juce::CriticalSection bindingLock;
    juce::String bindingId;
    PluginRole pluginRole = PluginRole::Master;

    // Shared across all FLint instances so multiple mixer inserts share one daemon connection.
    juce::SharedResourcePointer<flint::DaemonClient> daemonClient;

    // Lock-free bar-synced preview capture & loudness-matched audition player (Phase 5).
    flint::AudioCaptureEngine captureEngine;
    flint::AuditionPlayer auditionPlayer;

    JUCE_DECLARE_NON_COPYABLE_WITH_LEAK_DETECTOR (FLintAudioProcessor)
};
