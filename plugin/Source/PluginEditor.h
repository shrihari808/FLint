// SPDX-License-Identifier: AGPL-3.0-or-later
// FLint plugin. Copyright (C) 2026 The FLint authors.
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU Affero General Public License as published by the Free Software Foundation, either
// version 3 of the License, or (at your option) any later version. It is distributed WITHOUT
// ANY WARRANTY; see plugin/LICENSE for the full licence.

#pragma once

#include <JuceHeader.h>
#include "PluginProcessor.h"
#include "FLintLookAndFeel.h"
#include "TimelineView.h"
#include <memory>
#include <optional>
#include <vector>

class FLintAudioProcessorEditor  : public juce::AudioProcessorEditor,
                                   public flint::DaemonClient::Listener,
                                   public juce::ChangeListener,
                                   private juce::Timer
{
public:
    explicit FLintAudioProcessorEditor (FLintAudioProcessor&);
    ~FLintAudioProcessorEditor() override;

    void paint (juce::Graphics&) override;
    void resized() override;

    // flint::DaemonClient::Listener
    void daemonConnectionChanged (flint::DaemonClient::ConnectionState state, const juce::String& detail) override;
    void daemonEventReceived (const flint::DaemonEvent& event) override;

    // juce::ChangeListener (processor binding/role state changes)
    void changeListenerCallback (juce::ChangeBroadcaster* source) override;

private:
    void timerCallback() override;

    // Data refresh & actions
    void refreshAllFromDaemon();
    void refreshSessionState();      // coalesced: runs refreshSessionStateNow() from the timer
    void refreshSessionStateNow();
    void refreshProjectStatus();
    void showUnpushedChanges (const juce::StringArray& lines);
    void refreshSessionsList();
    void refreshProfile();
    void refreshDaemonSettings();
    void applyDaemonSettings (const flint::DaemonSettings& s);

    void handleCreateSession();
    void handleJoinSession();
    void handleBindExistingSession();
    void handlePush();
    void startPush();
    // Pull updates the bound project in place (asking first when it has unpushed changes);
    // "Open a copy" downloads into a separate folder and leaves the project alone.
    void handlePull (const juce::String& snapshotId);
    void handleOpenCopy (const juce::String& snapshotId);
    void startWorkingCopyPull (const juce::String& snapshotId);
    void startCopyPull (const juce::String& snapshotId);
    void handleReloadNow();
    void handleDismissReload();
    void handleRestoreUndone (const FLintAudioProcessor::UndonePull& undone);
    void handleKeepMine();
    void handleBackupsMenu();
    void handleLinkMenu();
    void refreshLinkableBindings();
    void applyProjectStatus (const flint::ProjectStatus& status);
    void updateBanners();
    bool daemonSupportsWorkingCopy() const;
    juce::String defaultCheckoutDir() const;
    void handleSync (bool all);
    void handlePrune (bool dryRun);
    void handleShare (bool readOnly);
    void handleRotate();
    void handleSaveProfile();
    void handleRecordPreviewToggle();
    void handleAuditionSnapshot (const flint::SnapshotInfo& snap, float seekNorm, bool fromPlayButton);
    void handleAuditionCapturedPreview (float seekNorm);
    void updateCaptureUiState();

    // Job tracking: one push / pull / sync / join at a time per editor
    bool isJobBusy() const;
    void beginJobRequest();
    void jobRequestFailed();
    void setActiveJob (const juce::String& jobId);
    void recheckActiveJob();
    void clearActiveJob();
    void updateJobUiState();
    void handleJobFinished (const flint::JobInfo& job);

    void updateHeaderAndVisibility();
    void layoutSettings (juce::Rectangle<int> viewBounds, bool bound);
    void updateTimelineView();
    void updateCompatibilityView();
    void setToast (const juce::String& message, juce::Colour accent, bool showPullButtons = false);
    void clearToast();
    juce::String readWorkspaceBaseSnapshotId (const juce::String& flpPath, const juce::String& sessionId) const;

    // -------------------------------------------------------------------------
    // Inner panels
    // -------------------------------------------------------------------------
    class PresenceStrip : public juce::Component
    {
    public:
        void setPeers (const std::vector<flint::PeerState>& p) { peers = p; repaint(); }
        void paint (juce::Graphics& g) override;
    private:
        std::vector<flint::PeerState> peers;
    };

    class CompatibilityContent : public juce::Component
    {
    public:
        void setReports (const std::vector<flint::CompatibilityReport>& r, bool hasSnapshots, int peerCount);
        void updateHeightForWidth (int width);
        void paint (juce::Graphics& g) override;
    private:
        std::vector<flint::CompatibilityReport> reports;
        bool sessionHasSnapshots = false;
        int totalPeers = 0;
    };

    class SetupCardBackdrop : public juce::Component
    {
    public:
        void paint (juce::Graphics& g) override;
    };

    class SettingsCardBackdrop : public juce::Component
    {
    public:
        /** Top of each settings card. Without a session (Settings opened from the Setup screen)
            the session-only cards (sync/storage, sharing) are left out: their tops are -1. */
        struct Layout { int profile, sync, sharing, about, thisComputer, total; };
        static Layout layoutFor (bool bound)
        {
            return bound ? Layout { 10, 96, 222, 370, 520, 658 }
                         : Layout { 10, -1, -1, 96, 246, 384 };
        }

        juce::String daemonVersionText;
        bool bound = true;
        void paint (juce::Graphics& g) override;
    };

    class UnpushedBanner : public juce::Component
    {
    public:
        juce::StringArray lines;
        void paint (juce::Graphics& g) override;
    };

    /** A message with one or two actions, stacked under the header (reload, new version...). */
    class ActionBanner : public juce::Component
    {
    public:
        ActionBanner();
        void show (const juce::String& message, juce::Colour colour,
                   const juce::String& primaryText, std::function<void()> primaryAction,
                   const juce::String& secondaryText = {}, std::function<void()> secondaryAction = nullptr);
        int heightForWidth (int width) const;
        void paint (juce::Graphics& g) override;
        void resized() override;

    private:
        juce::TextLayout layoutFor (int width) const;

        juce::String message;
        juce::Colour colour { flint::palette::accent };
        juce::TextButton primary, secondary;
        std::function<void()> onPrimary, onSecondary;
    };

    // -------------------------------------------------------------------------
    // Core state
    // -------------------------------------------------------------------------
    FLintAudioProcessor& audioProcessor;
    flint::FLintLookAndFeel lookAndFeel;
    // JUCE shows no tooltips without one of these (testing log #1). Declared after the look
    // and feel so it is destroyed first.
    juce::TooltipWindow tooltipWindow { this, 700 };
    juce::Component::SafePointer<FLintAudioProcessorEditor> safeThis { this };

    flint::DaemonClient::ConnectionState connState = flint::DaemonClient::ConnectionState::Disconnected;
    juce::String connDetail;
    juce::String downloadStatus;   // e.g. "Downloading 3 files . 12.4 MB" while files arrive for this session
    juce::String lastBoundSessionId;
    juce::String logDirPath;
    flint::ProfileInfo profile;
    std::vector<flint::SessionSummary> availableSessions;
    std::optional<flint::SessionState> sessionState;
    bool sessionRefreshPending = false;
    juce::uint32 sessionRefreshDueMs = 0;

    // Live unpushed diff (populated by flp_modified_on_disk WS events)
    juce::StringArray unpushedDiffLines;

    // Explicit base override (Checklist 4.4)
    juce::String explicitParentId;

    // Job tracking
    juce::String activeJobId;          // job the daemon is running for us, until it finishes
    bool jobRequestPending = false;    // request sent, job id not back yet
    bool pendingWorkingCopyPull = false;   // the running pull updates this project in place
    juce::String pullAfterPushSnapshotId;  // "Push mine first": pull this once the push succeeds
    bool pushCheckPending = false;         // asking the daemon whether FLint is saved before a push

    // Working copy (daemon feature "working_copy_pull")
    std::optional<flint::ProjectStatus> projectStatus;  // last GET /bindings/{id} for this instance
    juce::String hiddenNewVersionId;        // "Not now": hidden until a newer version arrives
    bool linkBannerHidden = false;
    std::vector<flint::BindingInfo> linkableBindings;   // projects FLint pulled on this computer
    ActionBanner undoneBanner, reloadBanner, copyBanner, newVersionBanner, linkBanner;
    int toastTop = 0;                       // set by resized(), used by paint()

    // Toast / Post-pull action state
    juce::String toastMessage;
    juce::Colour toastColour = flint::palette::accent;
    bool toastVisible = false;
    bool toastHasPullActions = false;
    juce::String lastPulledFlpPath;
    juce::String lastPulledDir;

    // Active async file chooser (must outlive launchAsync)
    std::unique_ptr<juce::FileChooser> fileChooser;

    // -------------------------------------------------------------------------
    // Header widgets
    // -------------------------------------------------------------------------
    juce::TextButton roleButton      { "Master" };
    juce::TextButton retryConnButton { "Retry" };
    juce::TextButton copyTicketBtn   { "Copy Ticket" };
    juce::TextButton unlinkBtn       { "Switch" };
    juce::TextButton setupSettingsBtn { "Settings" }; // Setup screen only: opens Settings before any session
    bool showSettingsOverSetup = false;
    PresenceStrip presenceStrip;

    // Toast / Foreign-binding banner actions
    juce::TextButton openInFlBtn     { "Open in FL Studio" };
    juce::TextButton showInFolderBtn { "Show in Folder" };
    juce::TextButton dismissToastBtn { "x" };
    juce::TextButton foreignJoinBtn  { "Join Session" };
    juce::TextButton foreignDismissBtn { "New Binding" };
    bool foreignBannerDismissed = false;

    // -------------------------------------------------------------------------
    // Session Setup Panel (unbound)
    // -------------------------------------------------------------------------
    juce::Viewport setupViewport;
    SetupCardBackdrop setupContent;

    juce::TextEditor createNameEditor;
    juce::TextEditor createFlpEditor;
    juce::TextButton createBrowseBtn { "Browse..." };
    juce::TextButton createSubmitBtn { "Create & Bind Session" };

    juce::TextEditor joinTicketEditor;
    juce::TextEditor joinFolderEditor;
    juce::TextButton joinBrowseBtn { "Browse..." };
    juce::TextButton joinSubmitBtn { "Join Session" };

    juce::ComboBox existingSessionBox;
    juce::TextEditor existingFlpEditor;
    juce::TextButton existingBrowseBtn { "Browse..." };
    juce::TextButton existingBindBtn   { "Bind Session" };

    // -------------------------------------------------------------------------
    // Main Tabbed Workspace (bound)
    // -------------------------------------------------------------------------
    juce::TabbedComponent tabs { juce::TabbedButtonBar::TabsAtTop };

    // Tab 1: Timeline
    juce::Component timelineTab;
    juce::TextEditor flpPathEditor;
    juce::TextButton flpBrowseBtn    { "Browse..." };
    juce::TextButton backupsBtn      { "Backups..." };
    UnpushedBanner unpushedBanner;
    juce::TextEditor pushNoteEditor;
    juce::TextButton clearBaseBtn    { "Clear base" };
    juce::TextButton pushBtn         { "Push" };

    // Phase 5: Bar-synced preview capture row
    juce::ComboBox captureBarsBox;
    juce::TextButton recPreviewBtn   { "Rec Preview" };
    flint::WaveformStrip capturedWaveform;
    juce::TextButton discardPreviewBtn { "x" };
    juce::Label captureStatusLabel;

    // Phase 5: Audition A/B footer bar
    juce::Component auditionBar;
    juce::Label auditionLabel;
    juce::TextButton auditionPlayPauseBtn { "Pause" };
    juce::TextButton auditionStopBtn      { "Stop" };
    juce::ToggleButton loudnessMatchToggle { "Same loudness" };

    juce::Viewport timelineViewport;
    flint::TimelineListComponent timelineList;

    // Local cache: blob hash -> materialized local path (avoids repeated /blobs fetches during A/B)
    std::map<juce::String, juce::String> materializedBlobPaths;

    // Tab 2: Compatibility
    juce::Component compatTab;
    juce::Viewport compatViewport;
    CompatibilityContent compatContent;

    // Tab 3: Settings & About
    juce::Component settingsTab;
    juce::Viewport settingsViewport;
    SettingsCardBackdrop settingsContent;

    juce::TextEditor displayNameEditor;
    juce::TextButton saveNameBtn     { "Save Name" };

    juce::TextButton syncLatestBtn   { "Sync Latest" };
    juce::TextButton syncAllBtn      { "Sync All" };
    juce::TextEditor pruneKeepEditor;
    juce::TextButton pruneDryBtn     { "Dry Run" };
    juce::TextButton pruneNowBtn     { "Prune Old Blobs" };

    juce::ToggleButton hideIpToggle  { "Hide my IP addresses in shared tickets" };
    juce::TextButton shareWriteBtn   { "Copy Write Ticket" };
    juce::TextButton shareReadBtn    { "Copy Read-Only Ticket (Seeder)" };
    juce::TextButton rotateBtn       { "Rotate Session..." };

    juce::TextButton sourceLinkBtn   { "View Source on GitHub" };

    // "This Computer" section: daemon settings (GET/PUT /settings)
    juce::ToggleButton autoStartToggle { "Start FLint in the background when I log in" };
    juce::TextEditor autoPruneEditor;
    juce::TextButton autoPruneApplyBtn { "Apply" };
    juce::TextButton openLogsBtn       { "Open Log Folder" };

    JUCE_DECLARE_NON_COPYABLE_WITH_LEAK_DETECTOR (FLintAudioProcessorEditor)
};
