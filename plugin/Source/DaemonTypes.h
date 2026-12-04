// SPDX-License-Identifier: AGPL-3.0-or-later
// FLint plugin. Copyright (C) 2026 The FLint authors.
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU Affero General Public License as published by the Free Software Foundation, either
// version 3 of the License, or (at your option) any later version. It is distributed WITHOUT
// ANY WARRANTY; see plugin/LICENSE for the full licence.

#pragma once

#include <JuceHeader.h>
#include <cstdint>
#include <optional>
#include <vector>

namespace flint
{

constexpr int kExpectedApiVersion = 1;

// -----------------------------------------------------------------------------
// Platform paths & helpers
// -----------------------------------------------------------------------------

/** Matches daemon's `resolve_data_dir()` (directories::ProjectDirs::from("dev", "FLint", "FLint")). */
inline juce::File getDaemonDataDir()
{
    auto envOverride = juce::SystemStats::getEnvironmentVariable ("FLINT_DATA_DIR", {});
    if (envOverride.isNotEmpty())
        return juce::File (envOverride);

   #if JUCE_WINDOWS
    auto localAppData = juce::SystemStats::getEnvironmentVariable ("LOCALAPPDATA", {});
    if (localAppData.isNotEmpty())
        return juce::File (localAppData).getChildFile ("FLint").getChildFile ("FLint").getChildFile ("data");
    return juce::File::getSpecialLocation (juce::File::userApplicationDataDirectory)
        .getChildFile ("FLint").getChildFile ("FLint").getChildFile ("data");
   #elif JUCE_MAC
    return juce::File::getSpecialLocation (juce::File::userHomeDirectory)
        .getChildFile ("Library")
        .getChildFile ("Application Support")
        .getChildFile ("dev.FLint.FLint");
   #else
    auto xdg = juce::SystemStats::getEnvironmentVariable ("XDG_DATA_HOME", {});
    if (xdg.isNotEmpty())
        return juce::File (xdg).getChildFile ("flint");
    return juce::File::getSpecialLocation (juce::File::userHomeDirectory)
        .getChildFile (".local").getChildFile ("share").getChildFile ("flint");
   #endif
}

inline juce::String generateRandomHexId (int numBytes = 16)
{
    juce::Random rng (juce::Time::getHighResolutionTicks());
    static const char* hex = "0123456789abcdef";
    juce::String out;
    out.preallocateBytes ((size_t) numBytes * 2);
    for (int i = 0; i < numBytes; ++i)
    {
        auto b = (uint8_t) rng.nextInt (256);
        out += hex[(b >> 4) & 0x0F];
        out += hex[b & 0x0F];
    }
    return out;
}

inline juce::String formatUnixTime (int64_t unixSecs)
{
    if (unixSecs <= 0)
        return {};
    juce::Time t (unixSecs * 1000);
    auto now = juce::Time::getCurrentTime();
    auto diff = now - t;
    auto secs = diff.inSeconds();
    if (secs >= 0 && secs < 60)
        return "just now";
    if (secs >= 60 && secs < 3600)
        return juce::String ((int) (secs / 60)) + "m ago";
    if (secs >= 3600 && secs < 86400)
        return juce::String ((int) (secs / 3600)) + "h ago";
    return t.formatted ("%b %d, %H:%M");
}

// -----------------------------------------------------------------------------
// API domain models (matching daemon/crates/flint-core/src/api.rs & lib.rs)
// -----------------------------------------------------------------------------

struct DaemonInfo
{
    int port = 0;
    juce::String token;
    int64_t pid = 0;
    int apiVersion = 0;
    juce::String daemonVersion;
    int64_t startedAt = 0;

    bool isValid() const { return port > 0 && port <= 65535 && token.isNotEmpty(); }

    static DaemonInfo fromVar (const juce::var& v)
    {
        DaemonInfo d;
        if (auto* obj = v.getDynamicObject())
        {
            d.port          = (int) obj->getProperty ("port");
            d.token         = obj->getProperty ("token").toString();
            d.pid           = (int64_t) obj->getProperty ("pid");
            d.apiVersion    = (int) obj->getProperty ("api_version");
            d.daemonVersion = obj->getProperty ("daemon_version").toString();
            d.startedAt     = (int64_t) obj->getProperty ("started_at");
        }
        return d;
    }
};

struct HealthInfo
{
    juce::String daemonVersion;
    int apiVersion = 0;
    juce::String nodeId;
    int64_t uptimeSecs = 0;
    juce::StringArray features;   // optional daemon features, e.g. "working_copy_pull"

    bool hasFeature (const juce::String& name) const { return features.contains (name); }

    static HealthInfo fromVar (const juce::var& v)
    {
        HealthInfo h;
        if (auto* obj = v.getDynamicObject())
        {
            h.daemonVersion = obj->getProperty ("daemon_version").toString();
            h.apiVersion    = (int) obj->getProperty ("api_version");
            h.nodeId        = obj->getProperty ("node_id").toString();
            h.uptimeSecs    = (int64_t) obj->getProperty ("uptime_secs");
            if (auto* arr = obj->getProperty ("features").getArray())
                for (const auto& f : *arr)
                    h.features.add (f.toString());
        }
        return h;
    }
};

/** Reads an optional JSON string (null or missing -> empty). */
inline juce::String optString (const juce::var& v)
{
    return (v.isVoid() || v.isUndefined()) ? juce::String() : v.toString();
}

/** The project file was replaced on disk (pull or restore) and FL Studio has not reopened it. */
struct PendingReloadInfo
{
    bool active = false;
    juce::String snapshotId;   // version now on disk (may be empty after a restore)
    juce::String backupId;     // backup of the file that was replaced (empty on a first checkout)
    juce::String reason;       // "pull" or "restore"

    static PendingReloadInfo fromVar (const juce::var& v)
    {
        PendingReloadInfo p;
        if (auto* obj = v.getDynamicObject())
        {
            p.active     = true;
            p.snapshotId = optString (obj->getProperty ("snapshot_id"));
            p.backupId   = optString (obj->getProperty ("backup_id"));
            p.reason     = obj->getProperty ("reason").toString();
        }
        return p;
    }
};

/** One entry of `GET /bindings/{id}/backups` (newest first). */
struct BackupInfo
{
    juce::String backupId;        // unix milliseconds
    juce::String flpName;
    juce::String baseSnapshotId;
    juce::String reason;          // "pull" or "restore"
    juce::String replacedBy;      // snapshot (pull) or backup (restore) that replaced the file
    int64_t size = 0;

    int64_t createdAtMs() const { return backupId.getLargeIntValue(); }

    static BackupInfo fromVar (const juce::var& v)
    {
        BackupInfo b;
        if (auto* obj = v.getDynamicObject())
        {
            b.backupId       = obj->getProperty ("backup_id").toString();
            b.flpName        = obj->getProperty ("flp_name").toString();
            b.baseSnapshotId = optString (obj->getProperty ("base_snapshot_id"));
            b.reason         = obj->getProperty ("reason").toString();
            b.replacedBy     = optString (obj->getProperty ("replaced_by"));
            b.size           = (int64_t) obj->getProperty ("size");
        }
        return b;
    }
};

/** One entry of `GET /bindings`. */
struct BindingInfo
{
    juce::String bindingId;
    juce::String sessionId;
    juce::String flpPath;
    int64_t updatedAt = 0;

    static BindingInfo fromVar (const juce::var& v)
    {
        BindingInfo b;
        if (auto* obj = v.getDynamicObject())
        {
            b.bindingId = obj->getProperty ("binding_id").toString();
            b.sessionId = obj->getProperty ("session_id").toString();
            b.flpPath   = obj->getProperty ("flp_path").toString();
            b.updatedAt = (int64_t) obj->getProperty ("updated_at");
        }
        return b;
    }
};

/** `flint_instances` in a manifest or pull result: unknown when missing (older daemons). */
inline std::optional<bool> flintSavedFrom (const juce::var& instances)
{
    if (auto* arr = instances.getArray())
        return ! arr->isEmpty();
    return std::nullopt;
}

struct ApiError
{
    juce::String code;
    juce::String message;

    bool hasError() const { return code.isNotEmpty() || message.isNotEmpty(); }

    static ApiError fromVar (const juce::var& v)
    {
        ApiError e;
        if (auto* obj = v.getDynamicObject())
        {
            e.code    = obj->getProperty ("code").toString();
            e.message = obj->getProperty ("message").toString();
        }
        return e;
    }
};

/** `GET/PUT /settings`: daemon settings for this computer. */
struct DaemonSettings
{
    int autoPruneKeep = 20;        // keep the newest N snapshots' files; 0 = automatic pruning off
    bool autoStart = false;        // start the daemon at login
    bool autoStartSupported = false;
    juce::String logDir;

    static DaemonSettings fromVar (const juce::var& v)
    {
        DaemonSettings s;
        if (auto* obj = v.getDynamicObject())
        {
            s.autoPruneKeep      = (int) obj->getProperty ("auto_prune_keep");
            s.autoStart          = (bool) obj->getProperty ("auto_start");
            s.autoStartSupported = (bool) obj->getProperty ("auto_start_supported");
            s.logDir             = obj->getProperty ("log_dir").toString();
        }
        return s;
    }
};

/** `GET/PUT /bindings/{binding_id}`: a plugin instance's binding on this machine plus what a
    push from it would record right now (ARCHITECTURE.md §5.4). */
struct ProjectStatus
{
    juce::String bindingId;
    juce::String sessionId;
    juce::String flpPath;
    bool flpExists = false;
    juce::String baseSnapshotId;      // what a push would be based on (empty: first push)
    juce::String latestSnapshotId;
    bool behindLatest = false;        // someone pushed after the base: a push starts a branch
    bool unpushedKnown = false;       // false when the daemon couldn't compute the diff (see error)
    juce::StringArray unpushedChanges; // empty + unpushedKnown: nothing to push
    juce::String error;
    PendingReloadInfo reloadRequired;  // FLint replaced the file; FL Studio must reopen it
    std::optional<bool> flintSaved;    // FLint is saved in the .flp (unknown: older daemon)
    juce::String latestAuthor;         // who pushed latestSnapshotId

    static ProjectStatus fromVar (const juce::var& v)
    {
        ProjectStatus s;
        if (auto* obj = v.getDynamicObject())
        {
            if (auto* b = obj->getProperty ("binding").getDynamicObject())
            {
                s.bindingId = b->getProperty ("binding_id").toString();
                s.sessionId = b->getProperty ("session_id").toString();
                s.flpPath   = b->getProperty ("flp_path").toString();
            }
            s.flpExists = (bool) obj->getProperty ("flp_exists");
            auto base   = obj->getProperty ("base_snapshot_id");
            auto latest = obj->getProperty ("latest_snapshot_id");
            s.baseSnapshotId   = base.isVoid()   ? juce::String() : base.toString();
            s.latestSnapshotId = latest.isVoid() ? juce::String() : latest.toString();
            s.behindLatest     = (bool) obj->getProperty ("behind_latest");
            if (auto* arr = obj->getProperty ("unpushed_changes").getArray())
            {
                s.unpushedKnown = true;
                for (const auto& line : *arr)
                    s.unpushedChanges.add (line.toString());
            }
            auto err = obj->getProperty ("error");
            s.error = err.isVoid() ? juce::String() : err.toString();
            s.reloadRequired = PendingReloadInfo::fromVar (obj->getProperty ("reload_required"));
            auto saved = obj->getProperty ("flint_saved");
            if (saved.isBool())
                s.flintSaved = (bool) saved;
            s.latestAuthor = optString (obj->getProperty ("latest_author"));
        }
        return s;
    }
};

struct ProfileInfo
{
    juce::String displayName;
    bool saved = false;

    static ProfileInfo fromVar (const juce::var& v)
    {
        ProfileInfo p;
        if (auto* obj = v.getDynamicObject())
        {
            p.displayName = obj->getProperty ("display_name").toString();
            p.saved       = (bool) obj->getProperty ("saved");
        }
        return p;
    }
};

struct SessionMeta
{
    juce::String name;
    juce::String createdBy;
    int64_t createdAt = 0;

    static SessionMeta fromVar (const juce::var& v)
    {
        SessionMeta m;
        if (auto* obj = v.getDynamicObject())
        {
            m.name      = obj->getProperty ("name").toString();
            m.createdBy = obj->getProperty ("created_by").toString();
            m.createdAt = (int64_t) obj->getProperty ("created_at");
        }
        return m;
    }
};

struct SessionSummary
{
    juce::String sessionId;
    std::optional<SessionMeta> meta;
    bool writable = true;

    juce::String displayTitle() const
    {
        if (meta.has_value() && meta->name.isNotEmpty())
            return meta->name;
        return sessionId.substring (0, 12);
    }

    static SessionSummary fromVar (const juce::var& v)
    {
        SessionSummary s;
        if (auto* obj = v.getDynamicObject())
        {
            s.sessionId = obj->getProperty ("session_id").toString();
            s.writable  = obj->hasProperty ("writable") ? (bool) obj->getProperty ("writable") : true;
            auto metaVar = obj->getProperty ("meta");
            if (metaVar.isObject())
                s.meta = SessionMeta::fromVar (metaVar);
        }
        return s;
    }
};

struct SessionCreated
{
    juce::String sessionId;
    juce::String inviteTicket;
    SessionMeta meta;

    static SessionCreated fromVar (const juce::var& v)
    {
        SessionCreated c;
        if (auto* obj = v.getDynamicObject())
        {
            c.sessionId    = obj->getProperty ("session_id").toString();
            c.inviteTicket = obj->getProperty ("invite_ticket").toString();
            c.meta         = SessionMeta::fromVar (obj->getProperty ("meta"));
        }
        return c;
    }
};

struct PeerState
{
    juce::String nodeId;
    juce::String displayName;
    juce::String flVersion;
    int installedPluginCount = 0;
    bool online = false;
    bool syncing = false;   // this daemon is downloading files from the peer right now
    bool isSelf = false;
    int64_t updatedAt = 0;

    static PeerState fromVar (const juce::var& v)
    {
        PeerState p;
        if (auto* obj = v.getDynamicObject())
        {
            p.nodeId               = obj->getProperty ("node_id").toString();
            p.displayName          = obj->getProperty ("display_name").toString();
            p.flVersion            = obj->getProperty ("fl_version").toString();
            p.installedPluginCount = (int) obj->getProperty ("installed_plugin_count");
            p.online               = (bool) obj->getProperty ("online");
            p.syncing              = (bool) obj->getProperty ("syncing");
            p.isSelf               = (bool) obj->getProperty ("is_self");
            p.updatedAt            = (int64_t) obj->getProperty ("updated_at");
        }
        return p;
    }
};

struct MissingPluginWarning
{
    juce::String pluginName;
    juce::String location;

    static MissingPluginWarning fromVar (const juce::var& v)
    {
        MissingPluginWarning w;
        if (auto* obj = v.getDynamicObject())
        {
            w.pluginName = obj->getProperty ("plugin_name").toString();
            w.location   = obj->getProperty ("location").toString();
        }
        return w;
    }
};

struct CompatibilityReport
{
    juce::String peerDisplayName;
    std::vector<MissingPluginWarning> missingPlugins;
    juce::String flVersionMismatch;

    bool isCompatible() const { return missingPlugins.empty() && flVersionMismatch.isEmpty(); }

    static CompatibilityReport fromVar (const juce::var& v)
    {
        CompatibilityReport r;
        if (auto* obj = v.getDynamicObject())
        {
            r.peerDisplayName   = obj->getProperty ("peer_display_name").toString();
            r.flVersionMismatch = obj->getProperty ("fl_version_mismatch").toString();
            if (auto* arr = obj->getProperty ("missing_plugins").getArray())
            {
                for (const auto& item : *arr)
                    r.missingPlugins.push_back (MissingPluginWarning::fromVar (item));
            }
        }
        return r;
    }
};

struct SnapshotInfo
{
    juce::String id;
    juce::StringArray parentIds;
    juce::String author;
    int64_t createdAt = 0;
    juce::String note;
    juce::String flpFilename;
    double bpm = 0.0;
    juce::String flVersion;
    juce::StringArray diffSummary;
    juce::StringArray missingSamples;
    int assetCount = 0;
    bool hasPreview = false;
    juce::String previewAudioBlob;
    std::vector<float> previewPeaks;
    std::optional<bool> flintSaved;   // FLint saved in this version (unknown: pushed by an older daemon)

    static SnapshotInfo fromVar (const juce::var& v)
    {
        SnapshotInfo s;
        if (auto* obj = v.getDynamicObject())
        {
            s.id               = obj->getProperty ("id").toString();
            s.author           = obj->getProperty ("author").toString();
            s.createdAt        = (int64_t) obj->getProperty ("created_at");
            s.note             = obj->getProperty ("note").toString();
            s.flpFilename      = obj->getProperty ("flp_filename").toString();
            s.previewAudioBlob = obj->getProperty ("preview_audio_blob").toString();
            s.hasPreview       = s.previewAudioBlob.isNotEmpty();

            if (auto* arr = obj->getProperty ("preview_peaks").getArray())
            {
                s.previewPeaks.reserve ((size_t) arr->size());
                for (const auto& pk : *arr)
                    s.previewPeaks.push_back (juce::jlimit (0.0f, 1.0f, (float) pk));
            }

            if (auto* arr = obj->getProperty ("parent_ids").getArray())
                for (const auto& p : *arr)
                    s.parentIds.add (p.toString());

            if (auto* arr = obj->getProperty ("diff_summary").getArray())
                for (const auto& d : *arr)
                    s.diffSummary.add (d.toString());

            if (auto* arr = obj->getProperty ("missing_samples").getArray())
                for (const auto& m : *arr)
                    s.missingSamples.add (m.toString());

            if (auto* manifest = obj->getProperty ("manifest").getDynamicObject())
            {
                s.bpm        = (double) manifest->getProperty ("bpm");
                s.flVersion  = manifest->getProperty ("fl_version").toString();
                s.flintSaved = flintSavedFrom (manifest->getProperty ("flint_instances"));
            }

            if (auto* assets = obj->getProperty ("assets").getDynamicObject())
                s.assetCount = assets->getProperties().size();
        }
        return s;
    }
};

struct SessionState
{
    SessionSummary session;
    std::vector<PeerState> peers;
    std::vector<SnapshotInfo> snapshots; // oldest first
    std::vector<CompatibilityReport> compatibility;
    int commentCount = 0;
    int crateItemCount = 0;

    int totalCompatibilityWarnings() const
    {
        int count = 0;
        for (const auto& r : compatibility)
        {
            count += (int) r.missingPlugins.size();
            if (r.flVersionMismatch.isNotEmpty())
                ++count;
        }
        return count;
    }

    static SessionState fromVar (const juce::var& v)
    {
        SessionState st;
        if (auto* obj = v.getDynamicObject())
        {
            st.session = SessionSummary::fromVar (obj->getProperty ("session"));

            if (auto* arr = obj->getProperty ("peers").getArray())
                for (const auto& p : *arr)
                    st.peers.push_back (PeerState::fromVar (p));

            if (auto* arr = obj->getProperty ("snapshots").getArray())
                for (const auto& s : *arr)
                    st.snapshots.push_back (SnapshotInfo::fromVar (s));

            if (auto* arr = obj->getProperty ("compatibility").getArray())
                for (const auto& c : *arr)
                    st.compatibility.push_back (CompatibilityReport::fromVar (c));

            if (auto* arr = obj->getProperty ("comments").getArray())
                st.commentCount = arr->size();

            if (auto* arr = obj->getProperty ("crate_items").getArray())
                st.crateItemCount = arr->size();
        }
        return st;
    }
};

struct PushResult
{
    SnapshotInfo snapshot;
    int newBlobs = 0;
    int reusedBlobs = 0;
    int64_t totalBytesIngested = 0;
    juce::StringArray missingSamples;
    juce::String parentSource;
    bool divergedFromLatest = false;
    juce::String latestSnapshotId;

    static PushResult fromVar (const juce::var& v)
    {
        PushResult r;
        if (auto* obj = v.getDynamicObject())
        {
            r.snapshot           = SnapshotInfo::fromVar (obj->getProperty ("snapshot"));
            r.newBlobs           = (int) obj->getProperty ("new_blobs");
            r.reusedBlobs        = (int) obj->getProperty ("reused_blobs");
            r.totalBytesIngested = (int64_t) obj->getProperty ("total_bytes_ingested");
            r.parentSource       = obj->getProperty ("parent_source").toString();
            r.divergedFromLatest = (bool) obj->getProperty ("diverged_from_latest");
            r.latestSnapshotId   = obj->getProperty ("latest_snapshot_id").toString();
            if (auto* arr = obj->getProperty ("missing_samples").getArray())
                for (const auto& m : *arr)
                    r.missingSamples.add (m.toString());
        }
        return r;
    }
};

struct PullResult
{
    SnapshotInfo snapshot;
    juce::String outputDir;
    juce::String flpPath;
    int filesWritten = 0;
    int downloadedBlobs = 0;
    int rewrittenSamplePaths = 0;
    juce::String originalFlpPath;
    bool inPlace = false;              // replaced the bound project (working-copy pull)
    juce::String backupId;             // backup of the replaced file
    int reusedLocalSamples = 0;
    std::optional<bool> flintSaved;    // FLint saved in the pulled .flp

    static PullResult fromVar (const juce::var& v)
    {
        PullResult r;
        if (auto* obj = v.getDynamicObject())
        {
            r.snapshot             = SnapshotInfo::fromVar (obj->getProperty ("snapshot"));
            r.outputDir            = obj->getProperty ("output_dir").toString();
            r.flpPath              = obj->getProperty ("flp_path").toString();
            r.filesWritten         = (int) obj->getProperty ("files_written");
            r.downloadedBlobs      = (int) obj->getProperty ("downloaded_blobs");
            r.rewrittenSamplePaths = (int) obj->getProperty ("rewritten_sample_paths");
            r.originalFlpPath      = optString (obj->getProperty ("original_flp_path"));
            r.inPlace              = (bool) obj->getProperty ("in_place");
            r.backupId             = optString (obj->getProperty ("backup_id"));
            r.reusedLocalSamples   = (int) obj->getProperty ("reused_local_samples");
            r.flintSaved           = flintSavedFrom (obj->getProperty ("flint_instances"));
        }
        return r;
    }
};

struct PrefetchReport
{
    int requested = 0;
    int alreadyLocal = 0;
    int downloaded = 0;
    juce::StringArray unavailable;

    static PrefetchReport fromVar (const juce::var& v)
    {
        PrefetchReport r;
        if (auto* obj = v.getDynamicObject())
        {
            r.requested    = (int) obj->getProperty ("requested");
            r.alreadyLocal = (int) obj->getProperty ("already_local");
            r.downloaded   = (int) obj->getProperty ("downloaded");
            if (auto* arr = obj->getProperty ("unavailable").getArray())
                for (const auto& u : *arr)
                    r.unavailable.add (u.toString());
        }
        return r;
    }
};

struct PruneReport
{
    int keptSnapshots = 0;
    int prunedSnapshots = 0;
    int releasedBlobs = 0;
    int legacyPinnedBlobs = 0;
    bool dryRun = false;

    static PruneReport fromVar (const juce::var& v)
    {
        PruneReport r;
        if (auto* obj = v.getDynamicObject())
        {
            r.keptSnapshots     = (int) obj->getProperty ("kept_snapshots");
            r.prunedSnapshots   = (int) obj->getProperty ("pruned_snapshots");
            r.releasedBlobs     = (int) obj->getProperty ("released_blobs");
            r.legacyPinnedBlobs = (int) obj->getProperty ("legacy_pinned_blobs");
            r.dryRun            = (bool) obj->getProperty ("dry_run");
        }
        return r;
    }
};

struct RotateResult
{
    juce::String oldSessionId;
    SessionCreated created;
    int copiedEntries = 0;

    static RotateResult fromVar (const juce::var& v)
    {
        RotateResult r;
        if (auto* obj = v.getDynamicObject())
        {
            r.oldSessionId  = obj->getProperty ("old_session_id").toString();
            r.created       = SessionCreated::fromVar (obj->getProperty ("created"));
            r.copiedEntries = (int) obj->getProperty ("copied_entries");
        }
        return r;
    }
};

struct JobInfo
{
    juce::String jobId;
    juce::String kind;   // "push", "pull", "sync", "join"
    juce::String sessionId;
    juce::String status; // "running", "succeeded", "failed"
    int64_t startedAt = 0;
    int64_t finishedAt = 0;
    std::optional<PushResult> pushResult;
    std::optional<PullResult> pullResult;
    std::optional<PrefetchReport> syncResult;
    int joinSnapshotsSynced = 0;
    ApiError error;

    static JobInfo fromVar (const juce::var& v)
    {
        JobInfo j;
        if (auto* obj = v.getDynamicObject())
        {
            j.jobId      = obj->getProperty ("job_id").toString();
            j.kind       = obj->getProperty ("kind").toString();
            j.sessionId  = obj->getProperty ("session_id").toString();
            j.status     = obj->getProperty ("status").toString();
            j.startedAt  = (int64_t) obj->getProperty ("started_at");
            j.finishedAt = (int64_t) obj->getProperty ("finished_at");

            auto errVar = obj->getProperty ("error");
            if (errVar.isObject())
                j.error = ApiError::fromVar (errVar);

            if (auto* outObj = obj->getProperty ("output").getDynamicObject())
            {
                if (outObj->hasProperty ("push"))
                    j.pushResult = PushResult::fromVar (outObj->getProperty ("push"));
                else if (outObj->hasProperty ("pull"))
                    j.pullResult = PullResult::fromVar (outObj->getProperty ("pull"));
                else if (outObj->hasProperty ("sync"))
                    j.syncResult = PrefetchReport::fromVar (outObj->getProperty ("sync"));
                else if (auto* joinObj = outObj->getProperty ("join").getDynamicObject())
                {
                    j.joinSnapshotsSynced = (int) joinObj->getProperty ("snapshots_synced");
                    j.syncResult = PrefetchReport::fromVar (joinObj->getProperty ("prefetch"));
                }
            }
        }
        return j;
    }
};

struct DaemonEvent
{
    enum class Type
    {
        Unknown,
        PeerPresence,
        SnapshotReceived,
        SyncProgress,
        CommentAdded,
        CrateItemAdded,
        FlpModifiedOnDisk,
        JobUpdated,
        SessionsChanged,
        EventsDropped,
        PullOverwritten,
        ProjectCopyDetected
    };

    Type type = Type::Unknown;
    juce::String sessionId;
    juce::String snapshotId;
    juce::String nodeId;
    juce::String displayName;
    bool online = false;
    bool remote = false;
    juce::String flpPath;
    juce::StringArray diffSummary;
    juce::String bindingId;          // flp_modified_on_disk
    bool syncing = false;            // peer_presence
    juce::String peerNodeId;         // sync_progress: peer being downloaded from
    int64_t files = 0;               // sync_progress
    int64_t bytesDone = 0;           // sync_progress
    bool finished = false;           // sync_progress
    std::optional<JobInfo> job;
    int64_t droppedCount = 0;
    juce::String restoreBackupId;    // pull_overwritten after a restore
    juce::String copyFlpPath;        // project_copy_detected (flpPath = the bound file)

    static DaemonEvent fromVar (const juce::var& v)
    {
        DaemonEvent ev;
        auto* obj = v.getDynamicObject();
        if (obj == nullptr)
            return ev;

        auto typeStr = obj->getProperty ("type").toString();
        if (typeStr == "peer_presence")
        {
            ev.type        = Type::PeerPresence;
            ev.sessionId   = obj->getProperty ("session_id").toString();
            ev.nodeId      = obj->getProperty ("node_id").toString();
            ev.displayName = obj->getProperty ("display_name").toString();
            ev.online      = (bool) obj->getProperty ("online");
            ev.syncing     = (bool) obj->getProperty ("syncing");
        }
        else if (typeStr == "snapshot_received")
        {
            ev.type       = Type::SnapshotReceived;
            ev.sessionId  = obj->getProperty ("session_id").toString();
            ev.snapshotId = obj->getProperty ("snapshot_id").toString();
            ev.remote     = (bool) obj->getProperty ("remote");
        }
        else if (typeStr == "sync_progress")
        {
            ev.type       = Type::SyncProgress;
            ev.sessionId  = obj->getProperty ("session_id").toString();
            auto peer     = obj->getProperty ("peer_node_id");
            ev.peerNodeId = peer.isVoid() ? juce::String() : peer.toString();
            ev.files      = (int64_t) obj->getProperty ("files");
            ev.bytesDone  = (int64_t) obj->getProperty ("bytes_done");
            ev.finished   = (bool) obj->getProperty ("finished");
        }
        else if (typeStr == "comment_added")
        {
            ev.type      = Type::CommentAdded;
            ev.sessionId = obj->getProperty ("session_id").toString();
        }
        else if (typeStr == "crate_item_added")
        {
            ev.type      = Type::CrateItemAdded;
            ev.sessionId = obj->getProperty ("session_id").toString();
        }
        else if (typeStr == "flp_modified_on_disk")
        {
            ev.type      = Type::FlpModifiedOnDisk;
            ev.sessionId = obj->getProperty ("session_id").toString();
            ev.flpPath   = obj->getProperty ("flp_path").toString();
            ev.bindingId = obj->getProperty ("binding_id").toString();
            if (auto* arr = obj->getProperty ("diff_summary").getArray())
                for (const auto& line : *arr)
                    ev.diffSummary.add (line.toString());
        }
        else if (typeStr == "job_updated")
        {
            ev.type = Type::JobUpdated;
            ev.job  = JobInfo::fromVar (obj->getProperty ("job"));
            if (ev.job.has_value())
                ev.sessionId = ev.job->sessionId;
        }
        else if (typeStr == "sessions_changed")
        {
            ev.type = Type::SessionsChanged;
        }
        else if (typeStr == "events_dropped")
        {
            ev.type         = Type::EventsDropped;
            ev.droppedCount = (int64_t) obj->getProperty ("count");
        }
        else if (typeStr == "pull_overwritten")
        {
            ev.type            = Type::PullOverwritten;
            ev.sessionId       = obj->getProperty ("session_id").toString();
            ev.bindingId       = obj->getProperty ("binding_id").toString();
            ev.snapshotId      = optString (obj->getProperty ("snapshot_id"));
            ev.restoreBackupId = optString (obj->getProperty ("restore_backup_id"));
            ev.flpPath         = obj->getProperty ("flp_path").toString();
        }
        else if (typeStr == "project_copy_detected")
        {
            ev.type        = Type::ProjectCopyDetected;
            ev.sessionId   = obj->getProperty ("session_id").toString();
            ev.bindingId   = obj->getProperty ("binding_id").toString();
            ev.flpPath     = obj->getProperty ("bound_flp").toString();
            ev.copyFlpPath = obj->getProperty ("copy_flp").toString();
        }
        return ev;
    }
};

// -----------------------------------------------------------------------------
// Local Binding Store (keeps session_id out of shared .flp files)
// -----------------------------------------------------------------------------

struct LocalBinding
{
    juce::String bindingId;
    juce::String sessionId;
    juce::String flpPath;
    juce::String pullOutDir;
    int64_t updatedAt = 0;

    bool isValid() const { return bindingId.isNotEmpty() && sessionId.isNotEmpty(); }
};

class LocalBindingsStore
{
public:
    static juce::File getStoreFile()
    {
        return getDaemonDataDir().getChildFile ("plugin_bindings.json");
    }

    static std::optional<LocalBinding> find (const juce::String& bindingId)
    {
        if (bindingId.isEmpty())
            return std::nullopt;

        const juce::ScopedLock sl (getLock());
        auto root = loadRoot();
        if (auto* obj = root.getDynamicObject())
        {
            auto entry = obj->getProperty (bindingId);
            if (auto* eObj = entry.getDynamicObject())
            {
                LocalBinding b;
                b.bindingId  = bindingId;
                b.sessionId  = eObj->getProperty ("session_id").toString();
                b.flpPath    = eObj->getProperty ("flp_path").toString();
                b.pullOutDir = eObj->getProperty ("pull_out_dir").toString();
                b.updatedAt  = (int64_t) eObj->getProperty ("updated_at");
                if (b.isValid())
                    return b;
            }
        }
        return std::nullopt;
    }

    static void save (const LocalBinding& binding)
    {
        if (! binding.isValid())
            return;

        const juce::ScopedLock sl (getLock());
        auto root = loadRoot().clone(); // edit a copy: the cached one stays as on disk if the write fails
        if (! root.isObject())
            root = new juce::DynamicObject();

        auto* entry = new juce::DynamicObject();
        entry->setProperty ("session_id", binding.sessionId);
        entry->setProperty ("flp_path", binding.flpPath);
        entry->setProperty ("pull_out_dir", binding.pullOutDir);
        entry->setProperty ("updated_at", juce::Time::currentTimeMillis() / 1000);

        root.getDynamicObject()->setProperty (binding.bindingId, juce::var (entry));
        writeRoot (root);
    }

    static void remove (const juce::String& bindingId)
    {
        if (bindingId.isEmpty())
            return;

        const juce::ScopedLock sl (getLock());
        auto root = loadRoot().clone();
        if (auto* obj = root.getDynamicObject())
        {
            obj->removeProperty (bindingId);
            writeRoot (root);
        }
    }

private:
    static juce::CriticalSection& getLock()
    {
        static juce::CriticalSection cs;
        return cs;
    }

    /** The parsed file, re-read only when its size or modification time changes. The editor
        asks for the binding on every repaint (15 times a second), and other FLint instances
        (possibly in other processes) may write the file at any time. Guarded by getLock(). */
    struct Cache
    {
        juce::var root;
        juce::Time modified;
        juce::int64 size = -1;
        bool valid = false;
    };

    static Cache& cache()
    {
        static Cache c;
        return c;
    }

    static juce::var loadRoot()
    {
        auto file = getStoreFile();
        auto& c = cache();
        if (! file.existsAsFile())
        {
            c.valid = false;
            return {};
        }
        const auto modified = file.getLastModificationTime();
        const auto size     = file.getSize();
        if (! c.valid || c.modified != modified || c.size != size)
        {
            c.root     = juce::JSON::parse (file);
            c.modified = modified;
            c.size     = size;
            c.valid    = true;
        }
        return c.root;
    }

    static void writeRoot (const juce::var& root)
    {
        auto file = getStoreFile();
        file.getParentDirectory().createDirectory();
        auto jsonText = juce::JSON::toString (root, false);
        cache().valid = false; // re-read on next use, whether or not the write worked
        if (! file.replaceWithText (jsonText))
            DBG ("FLint: could not write " << file.getFullPathName());
    }
};

} // namespace flint
