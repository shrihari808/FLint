// SPDX-License-Identifier: AGPL-3.0-or-later
// FLint plugin. Copyright (C) 2026 The FLint authors.
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU Affero General Public License as published by the Free Software Foundation, either
// version 3 of the License, or (at your option) any later version. It is distributed WITHOUT
// ANY WARRANTY; see plugin/LICENSE for the full licence.

#include "PluginProcessor.h"
#include "PluginEditor.h"

//==============================================================================
FLintAudioProcessor::FLintAudioProcessor()
#ifndef JucePlugin_PreferredChannelConfigurations
     : AudioProcessor (BusesProperties()
                     #if ! JucePlugin_IsMidiEffect
                      #if ! JucePlugin_IsSynth
                       .withInput  ("Input",  juce::AudioChannelSet::stereo(), true)
                      #endif
                       .withOutput ("Output", juce::AudioChannelSet::stereo(), true)
                     #endif
                       )
#endif
{
    daemonClient->addListener (this);
}

FLintAudioProcessor::~FLintAudioProcessor()
{
    aliveFlag->store (false);
    daemonClient->removeListener (this);
}

//==============================================================================
const juce::String FLintAudioProcessor::getName() const
{
    return JucePlugin_Name;
}

bool FLintAudioProcessor::acceptsMidi() const
{
   #if JucePlugin_WantsMidiInput
    return true;
   #else
    return false;
   #endif
}

bool FLintAudioProcessor::producesMidi() const
{
   #if JucePlugin_ProducesMidiOutput
    return true;
   #else
    return false;
   #endif
}

bool FLintAudioProcessor::isMidiEffect() const
{
   #if JucePlugin_IsMidiEffect
    return true;
   #else
    return false;
   #endif
}

double FLintAudioProcessor::getTailLengthSeconds() const
{
    return 0.0;
}

int FLintAudioProcessor::getNumPrograms()         { return 1; }
int FLintAudioProcessor::getCurrentProgram()      { return 0; }
void FLintAudioProcessor::setCurrentProgram (int) {}
const juce::String FLintAudioProcessor::getProgramName (int) { return {}; }
void FLintAudioProcessor::changeProgramName (int, const juce::String&) {}

//==============================================================================
void FLintAudioProcessor::prepareToPlay (double sampleRate, int samplesPerBlock)
{
    captureEngine.prepare (sampleRate, samplesPerBlock);
    auditionPlayer.prepare (sampleRate);
}
void FLintAudioProcessor::releaseResources() {}

#ifndef JucePlugin_PreferredChannelConfigurations
bool FLintAudioProcessor::isBusesLayoutSupported (const BusesLayout& layouts) const
{
  #if JucePlugin_IsMidiEffect
    juce::ignoreUnused (layouts);
    return true;
  #else
    if (layouts.getMainOutputChannelSet() != juce::AudioChannelSet::mono()
     && layouts.getMainOutputChannelSet() != juce::AudioChannelSet::stereo())
        return false;

   #if ! JucePlugin_IsSynth
    if (layouts.getMainOutputChannelSet() != layouts.getMainInputChannelSet())
        return false;
   #endif

    return true;
  #endif
}
#endif

void FLintAudioProcessor::processBlock (juce::AudioBuffer<float>& buffer, juce::MidiBuffer& midiMessages)
{
    juce::ignoreUnused (midiMessages);
    juce::ScopedNoDenormals noDenormals;

    // Transparent, allocation-free passthrough: only clear any extra output channels.
    const auto totalNumInputChannels  = getTotalNumInputChannels();
    const auto totalNumOutputChannels = getTotalNumOutputChannels();
    for (auto i = totalNumInputChannels; i < totalNumOutputChannels; ++i)
        buffer.clear (i, 0, buffer.getNumSamples());

    // Lock-free transport tracking from the DAW playhead.
    bool hasPlayHead = false;
    bool isPlayingNow = false;
    double curBpm = 120.0;
    int curNum = 4;
    int curDen = 4;
    int curBar = 1;
    double curBeat = 1.0;

    if (auto* ph = getPlayHead())
    {
        if (auto pos = ph->getPosition())
        {
            hasPlayHead  = true;
            isPlayingNow = pos->getIsPlaying();
            transport.hasValidPosition.store (true, std::memory_order_relaxed);
            transport.isPlaying.store (isPlayingNow, std::memory_order_relaxed);

            if (auto bpm = pos->getBpm())
            {
                curBpm = *bpm;
                transport.bpm.store (curBpm, std::memory_order_relaxed);
            }

            if (auto ts = pos->getTimeSignature())
            {
                curNum = juce::jmax (1, ts->numerator);
                curDen = juce::jmax (1, ts->denominator);
                transport.timeSigNum.store (curNum, std::memory_order_relaxed);
                transport.timeSigDen.store (curDen, std::memory_order_relaxed);
            }

            if (auto ppq = pos->getPpqPosition())
            {
                transport.ppqPosition.store (*ppq, std::memory_order_relaxed);

                if (auto barCount = pos->getBarCount())
                    curBar = (int) *barCount + 1;
                else
                {
                    const double quartersPerBar = (double) curNum * (4.0 / (double) curDen);
                    if (quartersPerBar > 0.0 && *ppq >= 0.0)
                        curBar = (int) (*ppq / quartersPerBar) + 1;
                }
                curBar = juce::jmax (1, curBar);
                transport.bar.store (curBar, std::memory_order_relaxed);

                if (auto barStart = pos->getPpqPositionOfLastBarStart())
                {
                    const double beatScale = (double) curDen / 4.0;
                    curBeat = juce::jmax (0.0, (*ppq - *barStart) * beatScale) + 1.0;
                }
                transport.beat.store (curBeat, std::memory_order_relaxed);
            }
        }
        else
        {
            transport.hasValidPosition.store (false, std::memory_order_relaxed);
        }
    }

    // 1. Feed incoming DAW audio into lock-free capture FIFO BEFORE mixing audition playback.
    captureEngine.pushAudioBlock (buffer, hasPlayHead, isPlayingNow, curBpm, curNum, curDen, curBar, curBeat);

    // 2. Mix loudness-matched audition preview playback (zero allocations, zero locks).
    auditionPlayer.mixIntoOutput (buffer);
}

//==============================================================================
bool FLintAudioProcessor::hasEditor() const { return true; }

juce::AudioProcessorEditor* FLintAudioProcessor::createEditor()
{
    return new FLintAudioProcessorEditor (*this);
}

//==============================================================================
// Persists ONLY a random local binding ID + plugin role inside the .flp.
// Never persists the session_id (which is a read key per ARCHITECTURE.md §7).
void FLintAudioProcessor::getStateInformation (juce::MemoryBlock& destData)
{
    juce::String id;
    PluginRole role;
    {
        const juce::ScopedLock sl (bindingLock);
        id   = bindingId;
        role = pluginRole;
    }

    juce::XmlElement xml ("FLintState");
    xml.setAttribute ("version", 1);
    xml.setAttribute ("bindingId", id);
    xml.setAttribute ("role", role == PluginRole::Track ? "track" : "master");
    copyXmlToBinary (xml, destData);
}

void FLintAudioProcessor::setStateInformation (const void* data, int sizeInBytes)
{
    if (data == nullptr || sizeInBytes <= 0)
        return;

    auto xml = getXmlFromBinary (data, sizeInBytes);
    if (xml == nullptr || ! xml->hasTagName ("FLintState"))
        return;

    const auto restoredId   = xml->getStringAttribute ("bindingId");
    const auto roleStr      = xml->getStringAttribute ("role", "master");
    const auto restoredRole = (roleStr == "track") ? PluginRole::Track : PluginRole::Master;

    {
        const juce::ScopedLock sl (bindingLock);
        bindingId  = restoredId;
        pluginRole = restoredRole;
    }

    // Project reopened: make sure the daemon watches it (or learn the binding from the daemon).
    projectJustOpened.store (true);
    registerBindingWithDaemon();
    adoptBindingFromDaemon();
    sendChangeMessage();
}

//==============================================================================
FLintAudioProcessor::TransportSnapshot FLintAudioProcessor::getTransportSnapshot() const
{
    TransportSnapshot s;
    s.bpm              = transport.bpm.load (std::memory_order_relaxed);
    s.timeSigNum       = transport.timeSigNum.load (std::memory_order_relaxed);
    s.timeSigDen       = transport.timeSigDen.load (std::memory_order_relaxed);
    s.bar              = transport.bar.load (std::memory_order_relaxed);
    s.beat             = transport.beat.load (std::memory_order_relaxed);
    s.ppqPosition      = transport.ppqPosition.load (std::memory_order_relaxed);
    s.isPlaying        = transport.isPlaying.load (std::memory_order_relaxed);
    s.hasValidPosition = transport.hasValidPosition.load (std::memory_order_relaxed);
    return s;
}

FLintAudioProcessor::PluginRole FLintAudioProcessor::getPluginRole() const
{
    const juce::ScopedLock sl (bindingLock);
    return pluginRole;
}

void FLintAudioProcessor::setPluginRole (PluginRole role)
{
    {
        const juce::ScopedLock sl (bindingLock);
        pluginRole = role;
    }
    sendChangeMessage();
}

juce::String FLintAudioProcessor::getBindingId() const
{
    const juce::ScopedLock sl (bindingLock);
    return bindingId;
}

std::optional<flint::LocalBinding> FLintAudioProcessor::getLocalBinding() const
{
    auto id = getBindingId();
    if (id.isEmpty())
        return std::nullopt;
    return flint::LocalBindingsStore::find (id);
}

bool FLintAudioProcessor::isForeignBinding() const
{
    auto id = getBindingId();
    return id.isNotEmpty() && ! flint::LocalBindingsStore::find (id).has_value();
}

void FLintAudioProcessor::bindSession (const juce::String& sessionId,
                                       const juce::String& flpPath,
                                       const juce::String& pullOutDir)
{
    juce::String id;
    {
        const juce::ScopedLock sl (bindingLock);
        if (bindingId.isEmpty())
            bindingId = flint::generateRandomHexId (16);
        id = bindingId;
    }

    flint::LocalBinding b;
    b.bindingId  = id;
    b.sessionId  = sessionId;
    b.flpPath    = flpPath;
    b.pullOutDir = pullOutDir;
    flint::LocalBindingsStore::save (b);
    registerBindingWithDaemon();
    sendChangeMessage();
}

void FLintAudioProcessor::updateBoundFlpPath (const juce::String& flpPath)
{
    auto existing = getLocalBinding();
    if (! existing.has_value())
        return;
    existing->flpPath = flpPath;
    flint::LocalBindingsStore::save (*existing);
    registerBindingWithDaemon();
    sendChangeMessage();
}

void FLintAudioProcessor::unbindSession()
{
    undonePull.reset();
    detectedCopyPath.clear();
    juce::String oldId;
    {
        const juce::ScopedLock sl (bindingLock);
        oldId = bindingId;
        bindingId.clear();
    }
    if (oldId.isNotEmpty())
    {
        flint::LocalBindingsStore::remove (oldId);
        // Stop the daemon watching the project. Errors are harmless: an unknown ID is ignored.
        daemonClient->deleteBinding (oldId, nullptr);
    }
    sendChangeMessage();
}

//==============================================================================
void FLintAudioProcessor::daemonConnectionChanged (flint::DaemonClient::ConnectionState state,
                                                   const juce::String&)
{
    if (state != flint::DaemonClient::ConnectionState::Connected)
        return;
    registerBindingWithDaemon();
    adoptBindingFromDaemon();
}

bool FLintAudioProcessor::isAboutThisProject (const flint::DaemonEvent& event) const
{
    const auto binding = getLocalBinding();
    if (! binding.has_value() || event.sessionId != binding->sessionId)
        return false;
    // Several FLint instances can share a project file: match the file as well as the id.
    return event.bindingId == binding->bindingId
        || (binding->flpPath.isNotEmpty() && event.flpPath.isNotEmpty()
            && juce::File (event.flpPath) == juce::File (binding->flpPath));
}

void FLintAudioProcessor::daemonEventReceived (const flint::DaemonEvent& event)
{
    if (event.type == flint::DaemonEvent::Type::PullOverwritten && isAboutThisProject (event))
    {
        undonePull = UndonePull { event.snapshotId, event.restoreBackupId };
        sendChangeMessage();
    }
    else if (event.type == flint::DaemonEvent::Type::ProjectCopyDetected && isAboutThisProject (event))
    {
        detectedCopyPath = event.copyFlpPath;
        sendChangeMessage();
    }
}

void FLintAudioProcessor::clearUndonePull()
{
    if (! undonePull.has_value())
        return;
    undonePull.reset();
    sendChangeMessage();
}

void FLintAudioProcessor::clearDetectedCopy()
{
    if (detectedCopyPath.isEmpty())
        return;
    detectedCopyPath.clear();
    sendChangeMessage();
}

void FLintAudioProcessor::registerBindingWithDaemon()
{
    auto binding = getLocalBinding();
    if (! binding.has_value() || binding->flpPath.isEmpty())
        return;
    if (daemonClient->getConnectionState() != flint::DaemonClient::ConnectionState::Connected)
        return;

    const bool opened = projectJustOpened.exchange (false);
    daemonClient->putBinding (binding->bindingId, binding->sessionId, binding->flpPath, opened,
                              [] (flint::DaemonClient::Result<flint::ProjectStatus> res)
    {
        if (! res.ok)
            DBG ("FLint: could not register project binding with the daemon: " + res.error.message);
    });
}

void FLintAudioProcessor::adoptBindingFromDaemon()
{
    const auto id = getBindingId();
    if (id.isEmpty() || getLocalBinding().has_value())
        return;
    if (daemonClient->getConnectionState() != flint::DaemonClient::ConnectionState::Connected)
        return;

    auto alive = aliveFlag;
    daemonClient->getBinding (id, [this, alive, id] (flint::DaemonClient::Result<flint::ProjectStatus> res)
    {
        // 404 means a collaborator's project: the editor offers to join the session.
        if (! alive->load() || ! res.ok || res.value.sessionId.isEmpty())
            return;
        if (getBindingId() != id || getLocalBinding().has_value())
            return;

        flint::LocalBinding b;
        b.bindingId = id;
        b.sessionId = res.value.sessionId;
        b.flpPath   = res.value.flpPath;
        flint::LocalBindingsStore::save (b);
        if (projectJustOpened.load())
            registerBindingWithDaemon(); // a pulled project FLint auto-bound: report it opened
        sendChangeMessage();
    });
}

//==============================================================================
juce::AudioProcessor* JUCE_CALLTYPE createPluginFilter()
{
    return new FLintAudioProcessor();
}
