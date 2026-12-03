// SPDX-License-Identifier: AGPL-3.0-or-later
// FLint plugin. Copyright (C) 2026 The FLint authors.
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU Affero General Public License as published by the Free Software Foundation, either
// version 3 of the License, or (at your option) any later version. It is distributed WITHOUT
// ANY WARRANTY; see plugin/LICENSE for the full licence.

#pragma once

#include "DaemonTypes.h"
#include <atomic>
#include <deque>
#include <functional>
#include <memory>

namespace flint
{

/**
 * Shared non-blocking HTTP + WebSocket client talking to `flint-daemon serve` on 127.0.0.1.
 *
 * Multiple FLint plugin instances share one instance via `juce::SharedResourcePointer<DaemonClient>`.
 * All socket I/O runs on dedicated background threads; callbacks and listener notifications are
 * marshalled onto the JUCE Message Thread via `juce::MessageManager::callAsync`.
 */
class DaemonClient
{
public:
    enum class ConnectionState
    {
        Disconnected,
        StartingDaemon,
        Connecting,
        Connected,
        VersionMismatch
    };

    struct Listener
    {
        virtual ~Listener() = default;
        virtual void daemonConnectionChanged (ConnectionState, const juce::String&) {}
        virtual void daemonEventReceived (const DaemonEvent&) {}
    };

    template <typename T>
    struct Result
    {
        bool ok = false;
        int statusCode = 0;
        T value {};
        ApiError error;
    };

    DaemonClient();
    ~DaemonClient();

    void addListener (Listener* l);
    void removeListener (Listener* l);

    ConnectionState getConnectionState() const;
    juce::String getConnectionDetail() const;
    HealthInfo getLastHealth() const;

    /** Triggers an immediate reconnect attempt (e.g. user clicked "Retry"). */
    void reconnectNow();

    // -------------------------------------------------------------------------
    // Async REST API (all callbacks execute on the JUCE Message Thread)
    // -------------------------------------------------------------------------

    void getProfile (std::function<void (Result<ProfileInfo>)> cb);
    void setProfile (const juce::String& displayName, std::function<void (Result<ProfileInfo>)> cb);

    void listSessions (std::function<void (Result<std::vector<SessionSummary>>)> cb);
    void createSession (const juce::String& name, std::function<void (Result<SessionCreated>)> cb);
    void joinSession (const juce::String& ticket, std::function<void (bool ok, juce::String sessionId, juce::String jobId, ApiError err)> cb);

    void getSessionState (const juce::String& sessionId, std::function<void (Result<SessionState>)> cb);

    void pushSession (const juce::String& sessionId,
                      const juce::String& flpPath,
                      const juce::String& note,
                      const juce::String& parentSnapshotId,
                      const juce::String& previewAudioPath,
                      const std::vector<float>& previewPeaks,
                      std::function<void (Result<juce::String /*jobId*/>)> cb);

    void getBlobPath (const juce::String& sessionId,
                      const juce::String& blobHash,
                      const juce::String& fileName,
                      std::function<void (Result<juce::String /*localPath*/>)> cb);

    void pullSession (const juce::String& sessionId,
                      const juce::String& snapshotId,
                      const juce::String& outDir,
                      bool rewriteSamplePaths,
                      std::function<void (Result<juce::String /*jobId*/>)> cb);

    void syncSession (const juce::String& sessionId,
                      bool allSnapshots,
                      std::function<void (Result<juce::String /*jobId*/>)> cb);

    void pruneSession (const juce::String& sessionId,
                       int keepCount,
                       bool dryRun,
                       std::function<void (Result<PruneReport>)> cb);

    void shareSession (const juce::String& sessionId,
                       bool readOnly,
                       bool hideIp,
                       std::function<void (Result<juce::String /*ticket*/>)> cb);

    void rotateSession (const juce::String& sessionId,
                        std::function<void (Result<RotateResult>)> cb);

    void getJob (const juce::String& jobId, std::function<void (Result<JobInfo>)> cb);

    // Project bindings (ARCHITECTURE.md §5.4). The daemon watches a bound .flp and sends
    // `flp_modified_on_disk` after each save. `getBinding` answers 404 (res.statusCode) when
    // this computer has no binding with that ID.
    void putBinding (const juce::String& bindingId,
                     const juce::String& sessionId,
                     const juce::String& flpPath,
                     std::function<void (Result<ProjectStatus>)> cb);
    void getBinding (const juce::String& bindingId, std::function<void (Result<ProjectStatus>)> cb);
    void deleteBinding (const juce::String& bindingId, std::function<void (Result<bool>)> cb);

    // Daemon settings for this computer (start at login, automatic pruning, log folder).
    void getSettings (std::function<void (Result<DaemonSettings>)> cb);
    /** Changes only the values given. */
    void putSettings (std::optional<int> autoPruneKeep,
                      std::optional<bool> autoStart,
                      std::function<void (Result<DaemonSettings>)> cb);

private:
    struct HttpResponse
    {
        bool connected = false;
        int statusCode = 0;
        juce::String body;
        juce::String transportError;
    };

    struct PendingTask
    {
        std::function<void()> work;
    };

    class EventLoopThread : public juce::Thread
    {
    public:
        explicit EventLoopThread (DaemonClient& o) : juce::Thread ("FLintDaemonWS"), owner (o) {}
        void run() override { owner.runEventLoop(); }
    private:
        DaemonClient& owner;
    };

    class HttpWorkerThread : public juce::Thread
    {
    public:
        explicit HttpWorkerThread (DaemonClient& o) : juce::Thread ("FLintDaemonHTTP"), owner (o) {}
        void run() override { owner.runHttpWorker(); }
    private:
        DaemonClient& owner;
    };

    void runEventLoop();
    void runHttpWorker();
    void enqueueHttp (std::function<void()> task);

    std::optional<DaemonInfo> readDaemonInfoFile() const;
    bool tryAutoLaunchDaemon();
    juce::File findDaemonExecutable() const;

    HttpResponse performHttpRequest (const DaemonInfo& info,
                                     const juce::String& method,
                                     const juce::String& path,
                                     const juce::String& jsonBody,
                                     int timeoutMs = 8000);

    /** Opens /events, reports Connected (with `connectedDetail`) once the handshake succeeds,
        and pumps events until the stream drops. False if the stream never opened. */
    bool runWebSocketSession (const DaemonInfo& info, const juce::String& connectedDetail);
    void setConnectionState (ConnectionState newState, const juce::String& detail);
    void dispatchEvent (DaemonEvent ev);

    DaemonInfo getActiveDaemonInfo() const;

    std::shared_ptr<std::atomic<bool>> aliveFlag = std::make_shared<std::atomic<bool>> (true);

    mutable juce::CriticalSection stateLock;
    ConnectionState connectionState = ConnectionState::Disconnected;
    juce::String connectionDetail = "Waiting for flint-daemon...";
    DaemonInfo activeInfo;
    HealthInfo lastHealth;
    bool launchAttempted = false;

    juce::CriticalSection listenerLock;
    juce::ListenerList<Listener> listeners;

    juce::CriticalSection queueLock;
    std::deque<PendingTask> httpQueue;

    EventLoopThread eventThread { *this };
    HttpWorkerThread httpThread { *this };

    JUCE_DECLARE_NON_COPYABLE_WITH_LEAK_DETECTOR (DaemonClient)
};

} // namespace flint
