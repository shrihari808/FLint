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
                             public juce::ChangeBroadcaster,
                             private flint::DaemonClient::Listener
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

    /** FL Studio saved the old project over a pull or restore (`pull_overwritten`). Kept here,
        not in the editor, so the warning survives closing the FLint window. Message thread. */
    struct UndonePull
    {
        juce::String snapshotId;       // the version that was pulled (empty after a restore)
        juce::String restoreBackupId;  // the backup that was restored, when a restore was undone
    };
    std::optional<UndonePull> getUndonePull() const { return undonePull; }
    void clearUndonePull();

    /** A copy of this project saved next to it with Save As (`project_copy_detected`). */
    juce::String getDetectedCopy() const { return detectedCopyPath; }
    void clearDetectedCopy();

private:
    // flint::DaemonClient::Listener: (re)register the binding whenever the daemon connects.
    void daemonConnectionChanged (flint::DaemonClient::ConnectionState state, const juce::String& detail) override;
    void daemonEventReceived (const flint::DaemonEvent& event) override;
    bool isAboutThisProject (const flint::DaemonEvent& event) const;

    std::optional<UndonePull> undonePull;  // message thread only
    juce::String detectedCopyPath;         // message thread only

    /** Tells the daemon about this instance's binding (PUT /bindings/{id}) so it watches the
        .flp and sends `flp_modified_on_disk` after each save. No-op until a .flp path is known
        or while the daemon is disconnected (it runs again on connect). */
    void registerBindingWithDaemon();

    /** If the .flp carried a binding ID that the plugin's local cache doesn't know but the
        daemon does, copy the daemon's binding into the cache. */
    void adoptBindingFromDaemon();

    /** Set when FL Studio loads the project (setStateInformation). The next registration
        tells the daemon, which clears a "reload required" left by a pull or restore. */
    std::atomic<bool> projectJustOpened { false };

    std::shared_ptr<std::atomic<bool>> aliveFlag = std::make_shared<std::atomic<bool>> (true);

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
