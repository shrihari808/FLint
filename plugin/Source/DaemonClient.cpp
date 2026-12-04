// SPDX-License-Identifier: AGPL-3.0-or-later
// FLint plugin. Copyright (C) 2026 The FLint authors.
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU Affero General Public License as published by the Free Software Foundation, either
// version 3 of the License, or (at your option) any later version. It is distributed WITHOUT
// ANY WARRANTY; see plugin/LICENSE for the full licence.

#include "DaemonClient.h"
#include <algorithm>
#include <cstring>

namespace flint
{

namespace
{

bool writeAll (juce::StreamingSocket& sock, const void* data, int numBytes)
{
    const auto* ptr = static_cast<const uint8_t*> (data);
    int remaining = numBytes;
    while (remaining > 0)
    {
        auto written = sock.write (ptr, remaining);
        if (written <= 0)
            return false;
        ptr += written;
        remaining -= written;
    }
    return true;
}

bool readExact (juce::StreamingSocket& sock, void* dest, int numBytes, juce::Thread* thread, int timeoutMs)
{
    auto* ptr = static_cast<uint8_t*> (dest);
    int remaining = numBytes;
    auto deadline = juce::Time::getMillisecondCounterHiRes() + (double) timeoutMs;

    while (remaining > 0)
    {
        if (thread != nullptr && thread->threadShouldExit())
            return false;

        int waitSlice = 200;
        if (timeoutMs > 0)
        {
            auto left = (int) (deadline - juce::Time::getMillisecondCounterHiRes());
            if (left <= 0)
                return false;
            waitSlice = juce::jmin (200, left);
        }

        auto ready = sock.waitUntilReady (true, waitSlice);
        if (ready < 0)
            return false;
        if (ready == 0)
            continue;

        auto got = sock.read (ptr, remaining, false);
        if (got <= 0)
            return false;
        ptr += got;
        remaining -= got;
    }
    return true;
}

bool readHttpHeaderBlock (juce::StreamingSocket& sock,
                          juce::String& outHeaders,
                          juce::MemoryBlock& outExcess,
                          juce::Thread* thread,
                          int timeoutMs)
{
    juce::MemoryBlock buf;
    char tmp[1024];
    auto deadline = juce::Time::getMillisecondCounterHiRes() + (double) timeoutMs;

    while (buf.getSize() < 65536)
    {
        if (thread != nullptr && thread->threadShouldExit())
            return false;

        auto left = (int) (deadline - juce::Time::getMillisecondCounterHiRes());
        if (left <= 0)
            return false;

        auto ready = sock.waitUntilReady (true, juce::jmin (200, left));
        if (ready < 0)
            return false;
        if (ready == 0)
            continue;

        auto got = sock.read (tmp, (int) sizeof (tmp), false);
        if (got <= 0)
            return false;

        buf.append (tmp, (size_t) got);

        const auto* data = static_cast<const char*> (buf.getData());
        auto size = buf.getSize();
        for (size_t i = 0; i + 3 < size; ++i)
        {
            if (data[i] == '\r' && data[i + 1] == '\n' && data[i + 2] == '\r' && data[i + 3] == '\n')
            {
                outHeaders = juce::String::fromUTF8 (data, (int) i);
                auto excessStart = i + 4;
                if (excessStart < size)
                    outExcess.append (data + excessStart, size - excessStart);
                return true;
            }
        }
    }
    return false;
}

juce::String decodeChunkedBody (const juce::MemoryBlock& raw)
{
    const auto* data = static_cast<const char*> (raw.getData());
    auto len = raw.getSize();
    size_t pos = 0;
    juce::MemoryBlock decoded;

    while (pos < len)
    {
        size_t lineEnd = pos;
        while (lineEnd + 1 < len && ! (data[lineEnd] == '\r' && data[lineEnd + 1] == '\n'))
            ++lineEnd;
        if (lineEnd + 1 >= len)
            break;

        auto sizeLine = juce::String::fromUTF8 (data + pos, (int) (lineEnd - pos)).upToFirstOccurrenceOf (";", false, false).trim();
        auto chunkSize = (size_t) sizeLine.getHexValue64();
        pos = lineEnd + 2;

        if (chunkSize == 0)
            break;
        if (pos + chunkSize > len)
            break;

        decoded.append (data + pos, chunkSize);
        pos += chunkSize;
        if (pos + 1 < len && data[pos] == '\r' && data[pos + 1] == '\n')
            pos += 2;
    }
    return juce::String::fromUTF8 (static_cast<const char*> (decoded.getData()), (int) decoded.getSize());
}

void sendMaskedWebSocketFrame (juce::StreamingSocket& sock, uint8_t opcode, const uint8_t* payload, size_t len)
{
    juce::MemoryBlock frame;
    uint8_t header[14];
    size_t headerLen = 0;

    header[headerLen++] = (uint8_t) (0x80 | (opcode & 0x0F)); // FIN + opcode
    if (len < 126)
    {
        header[headerLen++] = (uint8_t) (0x80 | len); // MASK bit set (client->server)
    }
    else if (len <= 65535)
    {
        header[headerLen++] = 0x80 | 126;
        header[headerLen++] = (uint8_t) ((len >> 8) & 0xFF);
        header[headerLen++] = (uint8_t) (len & 0xFF);
    }
    else
    {
        return; // Control frames are always <= 125 bytes
    }

    juce::Random rng (juce::Time::getHighResolutionTicks());
    uint8_t mask[4];
    for (int i = 0; i < 4; ++i)
    {
        mask[i] = (uint8_t) rng.nextInt (256);
        header[headerLen++] = mask[i];
    }

    frame.append (header, headerLen);
    if (len > 0 && payload != nullptr)
    {
        std::vector<uint8_t> masked (len);
        for (size_t i = 0; i < len; ++i)
            masked[i] = payload[i] ^ mask[i & 3];
        frame.append (masked.data(), len);
    }

    writeAll (sock, frame.getData(), (int) frame.getSize());
}

ApiError parseApiErrorFromResponse (int statusCode, const juce::String& body, const juce::String& transportError)
{
    if (transportError.isNotEmpty())
        return { "connection_error", transportError };

    auto parsed = juce::JSON::parse (body);
    auto err = ApiError::fromVar (parsed);
    if (err.hasError())
        return err;

    return { "http_" + juce::String (statusCode),
             body.isNotEmpty() ? body.substring (0, 200) : ("HTTP error " + juce::String (statusCode)) };
}

} // namespace

// =============================================================================
// DaemonClient lifecycle
// =============================================================================

DaemonClient::DaemonClient()
{
    eventThread.startThread();
    httpThread.startThread();
    slowHttpThread.startThread();
}

DaemonClient::~DaemonClient()
{
    aliveFlag->store (false);
    eventThread.signalThreadShouldExit();
    httpThread.signalThreadShouldExit();
    slowHttpThread.signalThreadShouldExit();
    eventThread.notify();
    httpThread.notify();
    slowHttpThread.notify();
    eventThread.stopThread (2500);
    httpThread.stopThread (2500);
    slowHttpThread.stopThread (2500);
}

void DaemonClient::addListener (Listener* l)
{
    const juce::ScopedLock sl (listenerLock);
    listeners.add (l);
}

void DaemonClient::removeListener (Listener* l)
{
    const juce::ScopedLock sl (listenerLock);
    listeners.remove (l);
}

DaemonClient::ConnectionState DaemonClient::getConnectionState() const
{
    const juce::ScopedLock sl (stateLock);
    return connectionState;
}

juce::String DaemonClient::getConnectionDetail() const
{
    const juce::ScopedLock sl (stateLock);
    return connectionDetail;
}

HealthInfo DaemonClient::getLastHealth() const
{
    const juce::ScopedLock sl (stateLock);
    return lastHealth;
}

DaemonInfo DaemonClient::getActiveDaemonInfo() const
{
    const juce::ScopedLock sl (stateLock);
    return activeInfo;
}

void DaemonClient::reconnectNow()
{
    {
        const juce::ScopedLock sl (stateLock);
        launchAttempted = false;
    }
    eventThread.notify();
}

void DaemonClient::setConnectionState (ConnectionState newState, const juce::String& detail)
{
    {
        const juce::ScopedLock sl (stateLock);
        if (connectionState == newState && connectionDetail == detail)
            return;
        connectionState  = newState;
        connectionDetail = detail;
    }

    auto alive = aliveFlag;
    juce::MessageManager::callAsync ([this, alive, newState, detail]()
    {
        if (! alive->load())
            return;
        const juce::ScopedLock sl (listenerLock);
        listeners.call ([&] (Listener& l) { l.daemonConnectionChanged (newState, detail); });
    });
}

void DaemonClient::dispatchEvent (DaemonEvent ev)
{
    auto alive = aliveFlag;
    juce::MessageManager::callAsync ([this, alive, ev = std::move (ev)]()
    {
        if (! alive->load())
            return;
        const juce::ScopedLock sl (listenerLock);
        listeners.call ([&] (Listener& l) { l.daemonEventReceived (ev); });
    });
}

// =============================================================================
// Discovery & Auto-Launch
// =============================================================================

std::optional<DaemonInfo> DaemonClient::readDaemonInfoFile() const
{
    auto file = getDaemonDataDir().getChildFile ("daemon.json");
    if (! file.existsAsFile())
        return std::nullopt;

    auto parsed = juce::JSON::parse (file);
    auto info = DaemonInfo::fromVar (parsed);
    if (! info.isValid())
        return std::nullopt;
    return info;
}

juce::File DaemonClient::findDaemonExecutable() const
{
    auto envBin = juce::SystemStats::getEnvironmentVariable ("FLINT_DAEMON_BIN", {});
    if (envBin.isNotEmpty())
    {
        juce::File f (envBin);
        if (f.existsAsFile())
            return f;
    }

   #if JUCE_WINDOWS
    const juce::String exeName = "flint-daemon.exe";
   #else
    const juce::String exeName = "flint-daemon";
   #endif

    juce::Array<juce::File> candidates;

    // 1. Sibling of plugin binary
    auto pluginDir = juce::File::getSpecialLocation (juce::File::currentExecutableFile).getParentDirectory();
    candidates.add (pluginDir.getChildFile (exeName));

   #if JUCE_WINDOWS
    // 2. Installer location: C:\Program Files\FLint since beta.2 (the installer needs admin so it
    //    can put the VST3 where FL Studio looks), then beta.1's per-user folder.
    auto programFiles = juce::SystemStats::getEnvironmentVariable ("ProgramW6432", {});
    if (programFiles.isEmpty())
        programFiles = juce::SystemStats::getEnvironmentVariable ("ProgramFiles", {});
    if (programFiles.isNotEmpty())
        candidates.add (juce::File (programFiles).getChildFile ("FLint").getChildFile (exeName));
    auto localAppData = juce::SystemStats::getEnvironmentVariable ("LOCALAPPDATA", {});
    if (localAppData.isNotEmpty())
        candidates.add (juce::File (localAppData).getChildFile ("Programs").getChildFile ("FLint").getChildFile (exeName));
   #elif JUCE_MAC
    candidates.add (juce::File::getSpecialLocation (juce::File::userHomeDirectory)
                        .getChildFile ("Library").getChildFile ("Application Support")
                        .getChildFile ("dev.FLint.FLint").getChildFile ("bin").getChildFile (exeName));
    candidates.add (juce::File ("/usr/local/bin").getChildFile (exeName));
   #endif

    // 3. Dev workspace builds (if running Standalone/VST3 from repo)
    auto walk = pluginDir;
    for (int i = 0; i < 6; ++i)
    {
        auto daemonDir = walk.getChildFile ("daemon");
        if (daemonDir.isDirectory())
        {
            candidates.add (daemonDir.getChildFile ("target").getChildFile ("release").getChildFile (exeName));
            candidates.add (daemonDir.getChildFile ("target").getChildFile ("debug").getChildFile (exeName));
            break;
        }
        auto parent = walk.getParentDirectory();
        if (parent == walk)
            break;
        walk = parent;
    }

    // 4. CARGO_TARGET_DIR override
    auto cargoTarget = juce::SystemStats::getEnvironmentVariable ("CARGO_TARGET_DIR", {});
    if (cargoTarget.isNotEmpty())
    {
        candidates.add (juce::File (cargoTarget).getChildFile ("release").getChildFile (exeName));
        candidates.add (juce::File (cargoTarget).getChildFile ("debug").getChildFile (exeName));
    }

    for (const auto& c : candidates)
    {
       #if JUCE_WINDOWS
        // The Windows installer ships `flintd.exe` next to `flint-daemon.exe`: prefer it (same
        // server, but it never opens a console window). macOS and Linux have no console window
        // to hide and ship only `flint-daemon`; a `flintd` left there by beta.1 is ignored.
        auto background = c.getSiblingFile ("flintd.exe");
        if (background.existsAsFile())
            return background;
       #endif
        if (c.existsAsFile())
            return c;
    }

    return {};
}

bool DaemonClient::tryAutoLaunchDaemon()
{
    auto exe = findDaemonExecutable();
    if (! exe.existsAsFile())
        return false;

    juce::ChildProcess proc;
    juce::StringArray args;
    args.add (exe.getFullPathName());
    args.add ("serve");
    // ChildProcess::start launches detached from our lifetime as long as we don't kill it.
    return proc.start (args, 0);
}

// =============================================================================
// Background Event Loop (Health check + WebSocket + Exponential Backoff)
// =============================================================================

void DaemonClient::runEventLoop()
{
    int backoffMs = 1000;

    while (! eventThread.threadShouldExit())
    {
        auto infoOpt = readDaemonInfoFile();

        if (! infoOpt.has_value())
        {
            bool shouldTryLaunch = false;
            {
                const juce::ScopedLock sl (stateLock);
                if (! launchAttempted)
                {
                    launchAttempted = true;
                    shouldTryLaunch = true;
                }
            }

            if (shouldTryLaunch && tryAutoLaunchDaemon())
            {
                setConnectionState (ConnectionState::StartingDaemon, "Starting flint-daemon...");
                eventThread.wait (1500);
                continue;
            }

            setConnectionState (ConnectionState::Disconnected,
                                "flint-daemon not running (start `flint-daemon serve`)");
            eventThread.wait (backoffMs);
            backoffMs = juce::jmin (backoffMs * 2, 8000);
            continue;
        }

        const auto info = *infoOpt;
        if (info.apiVersion != kExpectedApiVersion)
        {
            setConnectionState (ConnectionState::VersionMismatch,
                                "Daemon API v" + juce::String (info.apiVersion)
                                    + " != plugin v" + juce::String (kExpectedApiVersion)
                                    + ". Please update FLint.");
            eventThread.wait (5000);
            continue;
        }

        setConnectionState (ConnectionState::Connecting, "Connecting to 127.0.0.1:" + juce::String (info.port) + "...");

        auto healthResp = performHttpRequest (info, "GET", "/health", {}, 3000);
        if (! healthResp.connected || healthResp.statusCode != 200)
        {
            // Stale daemon.json? Allow a fresh launch attempt once.
            bool shouldTryLaunch = false;
            {
                const juce::ScopedLock sl (stateLock);
                if (! launchAttempted)
                {
                    launchAttempted = true;
                    shouldTryLaunch = true;
                }
            }
            if (shouldTryLaunch && tryAutoLaunchDaemon())
            {
                setConnectionState (ConnectionState::StartingDaemon, "Starting flint-daemon...");
                eventThread.wait (1500);
                continue;
            }

            setConnectionState (ConnectionState::Disconnected,
                                "Reconnecting to flint-daemon...");
            eventThread.wait (backoffMs);
            backoffMs = juce::jmin (backoffMs * 2, 8000);
            continue;
        }

        auto health = HealthInfo::fromVar (juce::JSON::parse (healthResp.body));
        if (health.apiVersion != kExpectedApiVersion)
        {
            setConnectionState (ConnectionState::VersionMismatch,
                                "Daemon API v" + juce::String (health.apiVersion)
                                    + " != plugin v" + juce::String (kExpectedApiVersion)
                                    + ". Please update FLint.");
            eventThread.wait (5000);
            continue;
        }

        {
            const juce::ScopedLock sl (stateLock);
            activeInfo = info;
            lastHealth = health;
        }

        // Reports Connected once the event stream is open, then blocks until it drops or
        // threadShouldExit(). Only a session that actually opened resets the backoff: if
        // /health answers but /events keeps failing, retries slow down instead of flipping
        // between Connected and Reconnecting every second.
        const bool opened = runWebSocketSession (info, "v" + health.daemonVersion + " (:" + juce::String (info.port) + ")");
        if (opened)
            backoffMs = 1000;

        if (! eventThread.threadShouldExit())
        {
            setConnectionState (ConnectionState::Disconnected, "Daemon connection lost, reconnecting...");
            eventThread.wait (backoffMs);
            backoffMs = juce::jmin (backoffMs * 2, 8000);
        }
    }
}

bool DaemonClient::runWebSocketSession (const DaemonInfo& info, const juce::String& connectedDetail)
{
    juce::StreamingSocket sock;
    if (! sock.connect ("127.0.0.1", info.port, 3000))
        return false;

    // Generate 16 random bytes for Sec-WebSocket-Key
    uint8_t nonce[16];
    juce::Random rng (juce::Time::getHighResolutionTicks());
    for (int i = 0; i < 16; ++i)
        nonce[i] = (uint8_t) rng.nextInt (256);
    auto wsKey = juce::Base64::toBase64 (nonce, sizeof (nonce));

    // IMPORTANT: Never send an `Origin` header (daemon rejects browser origins).
    juce::String req;
    req << "GET /events HTTP/1.1\r\n"
        << "Host: 127.0.0.1:" << info.port << "\r\n"
        << "Upgrade: websocket\r\n"
        << "Connection: Upgrade\r\n"
        << "Sec-WebSocket-Key: " << wsKey << "\r\n"
        << "Sec-WebSocket-Version: 13\r\n"
        << "X-FLint-Token: " << info.token << "\r\n"
        << "\r\n";

    auto reqUtf8 = req.toRawUTF8();
    if (! writeAll (sock, reqUtf8, (int) std::strlen (reqUtf8)))
        return false;

    juce::String headerText;
    juce::MemoryBlock buffered;
    if (! readHttpHeaderBlock (sock, headerText, buffered, &eventThread, 4000))
        return false;

    if (! headerText.startsWith ("HTTP/1.1 101"))
        return false;

    setConnectionState (ConnectionState::Connected, connectedDetail);

    // Frame reader helper that drains `buffered` first, then reads from `sock`.
    size_t bufferedPos = 0;
    auto readBytes = [&] (void* dest, size_t n) -> bool
    {
        auto* out = static_cast<uint8_t*> (dest);
        size_t need = n;
        if (bufferedPos < buffered.getSize())
        {
            auto avail = buffered.getSize() - bufferedPos;
            auto take = std::min (avail, need);
            std::memcpy (out, static_cast<const uint8_t*> (buffered.getData()) + bufferedPos, take);
            bufferedPos += take;
            out += take;
            need -= take;
        }
        if (need == 0)
            return true;
        return readExact (sock, out, (int) need, &eventThread, 0);
    };

    juce::MemoryBlock fragmentedMessage;

    while (! eventThread.threadShouldExit())
    {
        // Wait for next frame header without busy-spinning
        if (bufferedPos >= buffered.getSize())
        {
            auto ready = sock.waitUntilReady (true, 250);
            if (ready < 0)
                break;
            if (ready == 0)
                continue;
        }

        uint8_t h2[2];
        if (! readBytes (h2, 2))
            break;

        const bool fin    = (h2[0] & 0x80) != 0;
        const uint8_t op  = h2[0] & 0x0F;
        const bool masked = (h2[1] & 0x80) != 0;
        uint64_t payloadLen = h2[1] & 0x7F;

        if (payloadLen == 126)
        {
            uint8_t ext[2];
            if (! readBytes (ext, 2))
                break;
            payloadLen = ((uint64_t) ext[0] << 8) | (uint64_t) ext[1];
        }
        else if (payloadLen == 127)
        {
            uint8_t ext[8];
            if (! readBytes (ext, 8))
                break;
            payloadLen = 0;
            for (int i = 0; i < 8; ++i)
                payloadLen = (payloadLen << 8) | (uint64_t) ext[i];
        }

        // Guard against absurd frames (> 16 MB)
        if (payloadLen > 16u * 1024u * 1024u)
            break;

        uint8_t maskKey[4] = { 0, 0, 0, 0 };
        if (masked && ! readBytes (maskKey, 4))
            break;

        std::vector<uint8_t> payload ((size_t) payloadLen);
        if (payloadLen > 0 && ! readBytes (payload.data(), (size_t) payloadLen))
            break;

        if (masked)
        {
            for (size_t i = 0; i < payload.size(); ++i)
                payload[i] ^= maskKey[i & 3];
        }

        if (op == 0x8) // Close
        {
            sendMaskedWebSocketFrame (sock, 0x8, nullptr, 0);
            break;
        }
        if (op == 0x9) // Ping -> reply with Pong
        {
            sendMaskedWebSocketFrame (sock, 0xA, payload.data(), payload.size());
            continue;
        }
        if (op == 0xA) // Pong
        {
            continue;
        }

        if (op == 0x1) // Text frame
        {
            fragmentedMessage.reset();
            if (! payload.empty())
                fragmentedMessage.append (payload.data(), payload.size());
        }
        else if (op == 0x0) // Continuation frame
        {
            if (! payload.empty())
                fragmentedMessage.append (payload.data(), payload.size());
        }

        if (fin && (op == 0x1 || op == 0x0))
        {
            auto text = juce::String::fromUTF8 (static_cast<const char*> (fragmentedMessage.getData()),
                                                (int) fragmentedMessage.getSize());
            fragmentedMessage.reset();
            auto parsed = juce::JSON::parse (text);
            auto ev = DaemonEvent::fromVar (parsed);
            if (ev.type != DaemonEvent::Type::Unknown)
                dispatchEvent (std::move (ev));
        }
    }

    sock.close();
    return true;
}

// =============================================================================
// HTTP/1.1 Client (Loopback only, no Origin header)
// =============================================================================

DaemonClient::HttpResponse DaemonClient::performHttpRequest (const DaemonInfo& info,
                                                             const juce::String& method,
                                                             const juce::String& path,
                                                             const juce::String& jsonBody,
                                                             int timeoutMs)
{
    HttpResponse resp;
    if (! info.isValid())
    {
        resp.transportError = "Not connected to flint-daemon";
        return resp;
    }

    juce::StreamingSocket sock;
    if (! sock.connect ("127.0.0.1", info.port, juce::jmin (timeoutMs, 3000)))
    {
        resp.transportError = "Could not connect to 127.0.0.1:" + juce::String (info.port);
        return resp;
    }
    resp.connected = true;

    const auto bodyBytes = jsonBody.toRawUTF8();
    const auto bodyLen = (int) std::strlen (bodyBytes);

    // IMPORTANT: Never send an `Origin` header.
    juce::String req;
    req << method << " " << path << " HTTP/1.1\r\n"
        << "Host: 127.0.0.1:" << info.port << "\r\n"
        << "X-FLint-Token: " << info.token << "\r\n"
        << "Accept: application/json\r\n"
        << "Connection: close\r\n";

    if (bodyLen > 0)
    {
        req << "Content-Type: application/json\r\n"
            << "Content-Length: " << bodyLen << "\r\n";
    }
    else if (method == "POST" || method == "PUT")
    {
        req << "Content-Length: 0\r\n";
    }
    req << "\r\n";

    auto headerUtf8 = req.toRawUTF8();
    if (! writeAll (sock, headerUtf8, (int) std::strlen (headerUtf8))
        || (bodyLen > 0 && ! writeAll (sock, bodyBytes, bodyLen)))
    {
        resp.transportError = "Failed writing HTTP request";
        sock.close();
        return resp;
    }

    juce::String headerText;
    juce::MemoryBlock bodyBuf;
    if (! readHttpHeaderBlock (sock, headerText, bodyBuf, nullptr, timeoutMs))
    {
        resp.transportError = "Timed out waiting for daemon response";
        sock.close();
        return resp;
    }

    // Parse status line: HTTP/1.1 200 OK
    auto lines = juce::StringArray::fromLines (headerText);
    if (lines.isEmpty())
    {
        resp.transportError = "Empty HTTP response";
        sock.close();
        return resp;
    }

    auto statusTokens = juce::StringArray::fromTokens (lines[0], " ", "");
    if (statusTokens.size() >= 2)
        resp.statusCode = statusTokens[1].getIntValue();

    int contentLength = -1;
    bool chunked = false;
    for (int i = 1; i < lines.size(); ++i)
    {
        auto colon = lines[i].indexOfChar (':');
        if (colon < 0)
            continue;
        auto key = lines[i].substring (0, colon).trim().toLowerCase();
        auto val = lines[i].substring (colon + 1).trim();
        if (key == "content-length")
            contentLength = val.getIntValue();
        else if (key == "transfer-encoding" && val.containsIgnoreCase ("chunked"))
            chunked = true;
    }

    // Read remaining body bytes
    auto deadline = juce::Time::getMillisecondCounterHiRes() + (double) timeoutMs;
    char tmp[4096];

    if (contentLength >= 0)
    {
        while ((int) bodyBuf.getSize() < contentLength)
        {
            auto left = (int) (deadline - juce::Time::getMillisecondCounterHiRes());
            if (left <= 0)
                break;
            auto ready = sock.waitUntilReady (true, juce::jmin (200, left));
            if (ready < 0)
                break;
            if (ready == 0)
                continue;
            auto need = juce::jmin ((int) sizeof (tmp), contentLength - (int) bodyBuf.getSize());
            auto got = sock.read (tmp, need, false);
            if (got <= 0)
                break;
            bodyBuf.append (tmp, (size_t) got);
        }
        resp.body = juce::String::fromUTF8 (static_cast<const char*> (bodyBuf.getData()),
                                            juce::jmin ((int) bodyBuf.getSize(), contentLength));
    }
    else
    {
        // Read until connection closes (we sent Connection: close)
        while (true)
        {
            auto left = (int) (deadline - juce::Time::getMillisecondCounterHiRes());
            if (left <= 0)
                break;
            auto ready = sock.waitUntilReady (true, juce::jmin (200, left));
            if (ready < 0)
                break;
            if (ready == 0)
                continue;
            auto got = sock.read (tmp, (int) sizeof (tmp), false);
            if (got <= 0)
                break;
            bodyBuf.append (tmp, (size_t) got);
        }
        if (chunked)
            resp.body = decodeChunkedBody (bodyBuf);
        else
            resp.body = juce::String::fromUTF8 (static_cast<const char*> (bodyBuf.getData()), (int) bodyBuf.getSize());
    }

    sock.close();
    return resp;
}

// =============================================================================
// HTTP Worker Thread & Typed REST Methods
// =============================================================================

void DaemonClient::enqueueHttp (std::function<void()> task, bool slow)
{
    {
        const juce::ScopedLock sl (queueLock);
        (slow ? slowHttpQueue : httpQueue).push_back ({ std::move (task) });
    }
    (slow ? slowHttpThread : httpThread).notify();
}

void DaemonClient::runHttpWorker (juce::Thread& thread, bool slow)
{
    while (! thread.threadShouldExit())
    {
        PendingTask task;
        bool hasTask = false;
        {
            const juce::ScopedLock sl (queueLock);
            auto& queue = slow ? slowHttpQueue : httpQueue;
            if (! queue.empty())
            {
                task = std::move (queue.front());
                queue.pop_front();
                hasTask = true;
            }
        }

        if (hasTask && task.work)
            task.work();
        else
            thread.wait (200);
    }
}

template <typename T>
void DaemonClient::requestJson (const juce::String& method, const juce::String& path, const juce::String& body,
                                std::function<T (const juce::var&)> parse, std::function<void (Result<T>)> cb,
                                int timeoutMs, bool slow)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, method, path, body, timeoutMs,
                  parse = std::move (parse), cb = std::move (cb)]() mutable
    {
        auto resp = performHttpRequest (getActiveDaemonInfo(), method, path, body, timeoutMs);
        Result<T> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && resp.statusCode >= 200 && resp.statusCode < 300)
        {
            res.ok    = true;
            res.value = parse (juce::JSON::parse (resp.body));
        }
        else
        {
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);
        }
        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    }, slow);
}

void DaemonClient::getProfile (std::function<void (Result<ProfileInfo>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, cb = std::move (cb)]() mutable
    {
        auto resp = performHttpRequest (getActiveDaemonInfo(), "GET", "/profile", {});
        Result<ProfileInfo> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && resp.statusCode == 200)
        {
            res.ok    = true;
            res.value = ProfileInfo::fromVar (juce::JSON::parse (resp.body));
        }
        else
        {
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);
        }
        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    });
}

void DaemonClient::setProfile (const juce::String& displayName, std::function<void (Result<ProfileInfo>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, displayName, cb = std::move (cb)]() mutable
    {
        auto* body = new juce::DynamicObject();
        body->setProperty ("display_name", displayName);
        auto resp = performHttpRequest (getActiveDaemonInfo(), "PUT", "/profile", juce::JSON::toString (juce::var (body), true));
        Result<ProfileInfo> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && resp.statusCode == 200)
        {
            res.ok    = true;
            res.value = ProfileInfo::fromVar (juce::JSON::parse (resp.body));
        }
        else
        {
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);
        }
        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    });
}

void DaemonClient::listSessions (std::function<void (Result<std::vector<SessionSummary>>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, cb = std::move (cb)]() mutable
    {
        auto resp = performHttpRequest (getActiveDaemonInfo(), "GET", "/sessions", {});
        Result<std::vector<SessionSummary>> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && resp.statusCode == 200)
        {
            res.ok = true;
            auto parsed = juce::JSON::parse (resp.body);
            if (auto* arr = parsed.getArray())
                for (const auto& item : *arr)
                    res.value.push_back (SessionSummary::fromVar (item));
        }
        else
        {
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);
        }
        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    });
}

void DaemonClient::createSession (const juce::String& name, std::function<void (Result<SessionCreated>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, name, cb = std::move (cb)]() mutable
    {
        auto* body = new juce::DynamicObject();
        body->setProperty ("name", name);
        auto resp = performHttpRequest (getActiveDaemonInfo(), "POST", "/sessions", juce::JSON::toString (juce::var (body), true));
        Result<SessionCreated> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && (resp.statusCode == 200 || resp.statusCode == 201))
        {
            res.ok    = true;
            res.value = SessionCreated::fromVar (juce::JSON::parse (resp.body));
        }
        else
        {
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);
        }
        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    });
}

void DaemonClient::joinSession (const juce::String& ticket,
                                std::function<void (bool ok, juce::String sessionId, juce::String jobId, ApiError err)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, ticket, cb = std::move (cb)]() mutable
    {
        auto* body = new juce::DynamicObject();
        body->setProperty ("ticket", ticket);
        auto resp = performHttpRequest (getActiveDaemonInfo(), "POST", "/sessions/join", juce::JSON::toString (juce::var (body), true));
        bool ok = false;
        juce::String sid, jid;
        ApiError err;
        if (resp.connected && (resp.statusCode == 200 || resp.statusCode == 201 || resp.statusCode == 202))
        {
            auto parsed = juce::JSON::parse (resp.body);
            if (auto* obj = parsed.getDynamicObject())
            {
                sid = obj->getProperty ("session_id").toString();
                jid = obj->getProperty ("job_id").toString();
                ok  = sid.isNotEmpty();
            }
        }
        if (! ok)
            err = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);

        juce::MessageManager::callAsync ([alive, cb = std::move (cb), ok, sid, jid, err]() mutable
        {
            if (alive->load() && cb)
                cb (ok, sid, jid, err);
        });
    });
}

void DaemonClient::getSessionState (const juce::String& sessionId, std::function<void (Result<SessionState>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, sessionId, cb = std::move (cb)]() mutable
    {
        auto resp = performHttpRequest (getActiveDaemonInfo(), "GET", "/sessions/" + sessionId + "/state", {}, 10000);
        Result<SessionState> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && resp.statusCode == 200)
        {
            res.ok    = true;
            res.value = SessionState::fromVar (juce::JSON::parse (resp.body));
        }
        else
        {
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);
        }
        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    }, true); // slow lane: the full state can be large
}

void DaemonClient::pushSession (const juce::String& sessionId,
                                const juce::String& flpPath,
                                const juce::String& note,
                                const juce::String& parentSnapshotId,
                                const juce::String& previewAudioPath,
                                const std::vector<float>& previewPeaks,
                                std::function<void (Result<juce::String>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, sessionId, flpPath, note, parentSnapshotId, previewAudioPath, previewPeaks, cb = std::move (cb)]() mutable
    {
        auto* body = new juce::DynamicObject();
        body->setProperty ("flp_path", flpPath);
        body->setProperty ("note", note);
        if (parentSnapshotId.isNotEmpty())
            body->setProperty ("parent", parentSnapshotId);
        if (previewAudioPath.isNotEmpty())
        {
            body->setProperty ("preview_audio_path", previewAudioPath);
            juce::Array<juce::var> peaksArr;
            peaksArr.ensureStorageAllocated ((int) previewPeaks.size());
            for (float pk : previewPeaks)
                peaksArr.add (pk);
            body->setProperty ("preview_peaks", peaksArr);
        }

        auto resp = performHttpRequest (getActiveDaemonInfo(), "POST", "/sessions/" + sessionId + "/push",
                                        juce::JSON::toString (juce::var (body), true));
        Result<juce::String> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && (resp.statusCode == 200 || resp.statusCode == 202))
        {
            auto parsed = juce::JSON::parse (resp.body);
            if (auto* obj = parsed.getDynamicObject())
            {
                res.value = obj->getProperty ("job_id").toString();
                res.ok    = res.value.isNotEmpty();
            }
        }
        if (! res.ok)
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);

        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    });
}

void DaemonClient::getBlobPath (const juce::String& sessionId,
                                const juce::String& blobHash,
                                const juce::String& fileName,
                                std::function<void (Result<juce::String>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, sessionId, blobHash, fileName, cb = std::move (cb)]() mutable
    {
        juce::String path = "/sessions/" + sessionId + "/blobs/" + blobHash + "/path";
        if (fileName.isNotEmpty())
            path << "?name=" << juce::URL::addEscapeChars (fileName, true);

        // Allow up to 35s since the daemon may download the blob from a peer on demand.
        auto resp = performHttpRequest (getActiveDaemonInfo(), "GET", path, {}, 35000);
        Result<juce::String> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && resp.statusCode == 200)
        {
            auto parsed = juce::JSON::parse (resp.body);
            if (auto* obj = parsed.getDynamicObject())
            {
                res.value = obj->getProperty ("path").toString();
                res.ok    = res.value.isNotEmpty();
            }
        }
        if (! res.ok)
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);

        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    }, true); // slow lane: may download from a peer for up to 35 s
}

void DaemonClient::pullSession (const juce::String& sessionId,
                                const juce::String& snapshotId,
                                const juce::String& outDir,
                                const juce::String& bindingId,
                                bool rewriteSamplePaths,
                                std::function<void (Result<juce::String>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, sessionId, snapshotId, outDir, bindingId, rewriteSamplePaths, cb = std::move (cb)]() mutable
    {
        auto* body = new juce::DynamicObject();
        if (snapshotId.isNotEmpty())
            body->setProperty ("snapshot_id", snapshotId);
        if (outDir.isNotEmpty())
            body->setProperty ("out_dir", outDir);
        if (bindingId.isNotEmpty())
            body->setProperty ("binding_id", bindingId);
        body->setProperty ("rewrite_sample_paths", rewriteSamplePaths);

        auto resp = performHttpRequest (getActiveDaemonInfo(), "POST", "/sessions/" + sessionId + "/pull",
                                        juce::JSON::toString (juce::var (body), true));
        Result<juce::String> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && (resp.statusCode == 200 || resp.statusCode == 202))
        {
            auto parsed = juce::JSON::parse (resp.body);
            if (auto* obj = parsed.getDynamicObject())
            {
                res.value = obj->getProperty ("job_id").toString();
                res.ok    = res.value.isNotEmpty();
            }
        }
        if (! res.ok)
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);

        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    });
}

void DaemonClient::syncSession (const juce::String& sessionId,
                                bool allSnapshots,
                                std::function<void (Result<juce::String>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, sessionId, allSnapshots, cb = std::move (cb)]() mutable
    {
        auto* body = new juce::DynamicObject();
        body->setProperty ("all", allSnapshots);

        auto resp = performHttpRequest (getActiveDaemonInfo(), "POST", "/sessions/" + sessionId + "/sync",
                                        juce::JSON::toString (juce::var (body), true));
        Result<juce::String> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && (resp.statusCode == 200 || resp.statusCode == 202))
        {
            auto parsed = juce::JSON::parse (resp.body);
            if (auto* obj = parsed.getDynamicObject())
            {
                res.value = obj->getProperty ("job_id").toString();
                res.ok    = res.value.isNotEmpty();
            }
        }
        if (! res.ok)
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);

        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    });
}

void DaemonClient::pruneSession (const juce::String& sessionId,
                                 int keepCount,
                                 bool dryRun,
                                 std::function<void (Result<PruneReport>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, sessionId, keepCount, dryRun, cb = std::move (cb)]() mutable
    {
        auto* body = new juce::DynamicObject();
        body->setProperty ("keep", keepCount);
        body->setProperty ("dry_run", dryRun);

        auto resp = performHttpRequest (getActiveDaemonInfo(), "POST", "/sessions/" + sessionId + "/prune",
                                        juce::JSON::toString (juce::var (body), true));
        Result<PruneReport> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && resp.statusCode == 200)
        {
            res.ok    = true;
            res.value = PruneReport::fromVar (juce::JSON::parse (resp.body));
        }
        else
        {
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);
        }
        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    });
}

void DaemonClient::shareSession (const juce::String& sessionId,
                                 bool readOnly,
                                 bool hideIp,
                                 std::function<void (Result<juce::String>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, sessionId, readOnly, hideIp, cb = std::move (cb)]() mutable
    {
        auto* body = new juce::DynamicObject();
        body->setProperty ("read_only", readOnly);
        body->setProperty ("hide_ip", hideIp);

        auto resp = performHttpRequest (getActiveDaemonInfo(), "POST", "/sessions/" + sessionId + "/share",
                                        juce::JSON::toString (juce::var (body), true));
        Result<juce::String> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && resp.statusCode == 200)
        {
            auto parsed = juce::JSON::parse (resp.body);
            if (auto* obj = parsed.getDynamicObject())
            {
                res.value = obj->getProperty ("ticket").toString();
                res.ok    = res.value.isNotEmpty();
            }
        }
        if (! res.ok)
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);

        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    });
}

void DaemonClient::rotateSession (const juce::String& sessionId,
                                  std::function<void (Result<RotateResult>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, sessionId, cb = std::move (cb)]() mutable
    {
        auto resp = performHttpRequest (getActiveDaemonInfo(), "POST", "/sessions/" + sessionId + "/rotate", "{}", 15000);
        Result<RotateResult> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && resp.statusCode == 200)
        {
            res.ok    = true;
            res.value = RotateResult::fromVar (juce::JSON::parse (resp.body));
        }
        else
        {
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);
        }
        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    }, true); // slow lane
}

void DaemonClient::getJob (const juce::String& jobId, std::function<void (Result<JobInfo>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, jobId, cb = std::move (cb)]() mutable
    {
        auto resp = performHttpRequest (getActiveDaemonInfo(), "GET", "/jobs/" + jobId, {});
        Result<JobInfo> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && resp.statusCode == 200)
        {
            res.ok    = true;
            res.value = JobInfo::fromVar (juce::JSON::parse (resp.body));
        }
        else
        {
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);
        }
        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    });
}

void DaemonClient::putBinding (const juce::String& bindingId,
                               const juce::String& sessionId,
                               const juce::String& flpPath,
                               bool projectOpened,
                               std::function<void (Result<ProjectStatus>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, bindingId, sessionId, flpPath, projectOpened, cb = std::move (cb)]() mutable
    {
        auto* body = new juce::DynamicObject();
        body->setProperty ("session_id", sessionId);
        body->setProperty ("flp_path", flpPath);
        if (projectOpened)
            body->setProperty ("project_opened", true);
        auto resp = performHttpRequest (getActiveDaemonInfo(), "PUT", "/bindings/" + bindingId,
                                        juce::JSON::toString (juce::var (body), true), 10000);
        Result<ProjectStatus> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && resp.statusCode == 200)
        {
            res.ok    = true;
            res.value = ProjectStatus::fromVar (juce::JSON::parse (resp.body));
        }
        else
        {
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);
        }
        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    });
}

void DaemonClient::getBinding (const juce::String& bindingId, std::function<void (Result<ProjectStatus>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, bindingId, cb = std::move (cb)]() mutable
    {
        auto resp = performHttpRequest (getActiveDaemonInfo(), "GET", "/bindings/" + bindingId, {}, 10000);
        Result<ProjectStatus> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && resp.statusCode == 200)
        {
            res.ok    = true;
            res.value = ProjectStatus::fromVar (juce::JSON::parse (resp.body));
        }
        else
        {
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);
        }
        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    });
}

void DaemonClient::getSettings (std::function<void (Result<DaemonSettings>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, cb = std::move (cb)]() mutable
    {
        auto resp = performHttpRequest (getActiveDaemonInfo(), "GET", "/settings", {});
        Result<DaemonSettings> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && resp.statusCode == 200)
        {
            res.ok    = true;
            res.value = DaemonSettings::fromVar (juce::JSON::parse (resp.body));
        }
        else
        {
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);
        }
        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    });
}

void DaemonClient::putSettings (std::optional<int> autoPruneKeep,
                                std::optional<bool> autoStart,
                                std::function<void (Result<DaemonSettings>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, autoPruneKeep, autoStart, cb = std::move (cb)]() mutable
    {
        auto* body = new juce::DynamicObject();
        if (autoPruneKeep.has_value())
            body->setProperty ("auto_prune_keep", *autoPruneKeep);
        if (autoStart.has_value())
            body->setProperty ("auto_start", *autoStart);
        auto resp = performHttpRequest (getActiveDaemonInfo(), "PUT", "/settings",
                                        juce::JSON::toString (juce::var (body), true));
        Result<DaemonSettings> res;
        res.statusCode = resp.statusCode;
        if (resp.connected && resp.statusCode == 200)
        {
            res.ok    = true;
            res.value = DaemonSettings::fromVar (juce::JSON::parse (resp.body));
        }
        else
        {
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);
        }
        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    });
}

void DaemonClient::listBindings (std::function<void (Result<std::vector<BindingInfo>>)> cb)
{
    requestJson<std::vector<BindingInfo>> ("GET", "/bindings", {},
        [] (const juce::var& v)
        {
            std::vector<BindingInfo> out;
            if (auto* arr = v.getArray())
                for (const auto& b : *arr)
                    out.push_back (BindingInfo::fromVar (b));
            return out;
        },
        std::move (cb));
}

void DaemonClient::listBackups (const juce::String& bindingId,
                                std::function<void (Result<std::vector<BackupInfo>>)> cb)
{
    requestJson<std::vector<BackupInfo>> ("GET", "/bindings/" + bindingId + "/backups", {},
        [] (const juce::var& v)
        {
            std::vector<BackupInfo> out;
            if (auto* arr = v.getArray())
                for (const auto& b : *arr)
                    out.push_back (BackupInfo::fromVar (b));
            return out;
        },
        std::move (cb));
}

void DaemonClient::restoreBackup (const juce::String& bindingId, const juce::String& backupId,
                                  std::function<void (Result<ProjectStatus>)> cb)
{
    auto* body = new juce::DynamicObject();
    body->setProperty ("backup_id", backupId);
    requestJson<ProjectStatus> ("POST", "/bindings/" + bindingId + "/restore",
                                juce::JSON::toString (juce::var (body), true),
                                [] (const juce::var& v) { return ProjectStatus::fromVar (v); },
                                std::move (cb), 15000);
}

void DaemonClient::setReloadState (const juce::String& bindingId, const juce::String& action,
                                   std::function<void (Result<ProjectStatus>)> cb)
{
    auto* body = new juce::DynamicObject();
    body->setProperty ("action", action);
    requestJson<ProjectStatus> ("POST", "/bindings/" + bindingId + "/reload-state",
                                juce::JSON::toString (juce::var (body), true),
                                [] (const juce::var& v) { return ProjectStatus::fromVar (v); },
                                std::move (cb), 10000);
}

void DaemonClient::deleteBinding (const juce::String& bindingId, std::function<void (Result<bool>)> cb)
{
    auto alive = aliveFlag;
    enqueueHttp ([this, alive, bindingId, cb = std::move (cb)]() mutable
    {
        auto resp = performHttpRequest (getActiveDaemonInfo(), "DELETE", "/bindings/" + bindingId, {});
        Result<bool> res;
        res.statusCode = resp.statusCode;
        // 404: the daemon never had it (e.g. bound before it supported bindings). Same outcome.
        if (resp.connected && (resp.statusCode == 204 || resp.statusCode == 200 || resp.statusCode == 404))
        {
            res.ok    = true;
            res.value = true;
        }
        else
        {
            res.error = parseApiErrorFromResponse (resp.statusCode, resp.body, resp.transportError);
        }
        juce::MessageManager::callAsync ([alive, cb = std::move (cb), res = std::move (res)]() mutable
        {
            if (alive->load() && cb)
                cb (std::move (res));
        });
    });
}

} // namespace flint
