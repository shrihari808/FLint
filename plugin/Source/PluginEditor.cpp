// SPDX-License-Identifier: AGPL-3.0-or-later
// FLint plugin. Copyright (C) 2026 The FLint authors.
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU Affero General Public License as published by the Free Software Foundation, either
// version 3 of the License, or (at your option) any later version. It is distributed WITHOUT
// ANY WARRANTY; see plugin/LICENSE for the full licence.

#include "PluginProcessor.h"
#include "PluginEditor.h"
#include "ChoiceOverlay.h"

using namespace flint;

// =============================================================================
// PresenceStrip
// =============================================================================

void FLintAudioProcessorEditor::PresenceStrip::paint (juce::Graphics& g)
{
    auto area = getLocalBounds();
    if (peers.empty())
    {
        g.setColour (palette::textMuted);
        g.setFont (juce::Font (juce::FontOptions (11.5f)));
        g.drawText ("No collaborators yet: share your invite ticket", area, juce::Justification::centredLeft, true);
        return;
    }

    int x = area.getX();
    const int y = area.getY() + 2;
    const int h = area.getHeight() - 4;
    g.setFont (juce::Font (juce::FontOptions (11.5f, juce::Font::bold)));

    for (const auto& peer : peers)
    {
        auto name = peer.displayName.isNotEmpty() ? peer.displayName : peer.nodeId.substring (0, 8);
        juce::String label = peer.isSelf ? name + " (You)"
                                         : name + text::dot + (peer.syncing ? "Syncing" : (peer.online ? "Online" : "Offline"));
        int textW = (int) std::ceil (juce::GlyphArrangement::getStringWidth (g.getCurrentFont(), label));
        int pillW = textW + 24;
        if (x + pillW > area.getRight())
            break;

        juce::Rectangle<float> pill ((float) x, (float) y, (float) pillW, (float) h);
        g.setColour (peer.online ? palette::online.withAlpha (0.14f) : palette::bgElevated);
        g.fillRoundedRectangle (pill, (float) h * 0.5f);
        g.setColour (peer.online ? palette::online.withAlpha (0.45f) : palette::border);
        g.drawRoundedRectangle (pill, (float) h * 0.5f, 1.0f);

        // Status dot
        g.setColour (peer.online ? palette::online : palette::textMuted);
        g.fillEllipse ((float) x + 7.0f, (float) y + (float) h * 0.5f - 3.0f, 6.0f, 6.0f);

        g.setColour (peer.online ? palette::textPrimary : palette::textSecondary);
        g.drawText (label, x + 17, y, textW + 4, h, juce::Justification::centredLeft, false);

        x += pillW + 6;
    }
}

// =============================================================================
// CompatibilityContent
// =============================================================================

void FLintAudioProcessorEditor::CompatibilityContent::setReports (const std::vector<CompatibilityReport>& r,
                                                                  bool hasSnapshots,
                                                                  int peerCount)
{
    reports             = r;
    sessionHasSnapshots = hasSnapshots;
    totalPeers          = peerCount;
    updateHeightForWidth (juce::jmax (380, getWidth()));
    repaint();
}

void FLintAudioProcessorEditor::CompatibilityContent::updateHeightForWidth (int width)
{
    if (reports.empty())
    {
        setSize (width, 160);
        return;
    }

    int y = 12;
    for (const auto& rep : reports)
    {
        int cardH = 44;
        if (rep.isCompatible())
            cardH += 22;
        else
        {
            if (rep.flVersionMismatch.isNotEmpty())
                cardH += 24;
            cardH += (int) rep.missingPlugins.size() * 22 + 8;
        }
        y += cardH + 10;
    }
    setSize (width, juce::jmax (160, y + 12));
}

void FLintAudioProcessorEditor::CompatibilityContent::paint (juce::Graphics& g)
{
    g.fillAll (palette::bgDark);

    if (reports.empty())
    {
        g.setColour (palette::textMuted);
        g.setFont (juce::Font (juce::FontOptions (13.0f)));
        juce::String msg = ! sessionHasSnapshots
                               ? "Push your first version to run plugin compatibility checks."
                               : (totalPeers <= 1
                                      ? "No other collaborators in this session yet.\nOnce a collaborator joins, missing plugins will appear here."
                                      : "All collaborators have every plugin used in the latest version.");
        g.drawFittedText (msg, getLocalBounds().reduced (24), juce::Justification::centred, 4);
        return;
    }

    int y = 12;
    const int x = 12;
    const int w = getWidth() - 24;

    for (const auto& rep : reports)
    {
        int cardH = 44;
        if (rep.isCompatible())
            cardH += 22;
        else
        {
            if (rep.flVersionMismatch.isNotEmpty())
                cardH += 24;
            cardH += (int) rep.missingPlugins.size() * 22 + 8;
        }

        juce::Rectangle<int> card (x, y, w, cardH);
        g.setColour (palette::bgSurface);
        g.fillRoundedRectangle (card.toFloat(), 8.0f);
        g.setColour (rep.isCompatible() ? palette::online.withAlpha (0.45f) : palette::warning.withAlpha (0.65f));
        g.drawRoundedRectangle (card.toFloat().reduced (0.5f), 8.0f, 1.0f);

        auto inner = card.reduced (12, 10);
        auto header = inner.removeFromTop (22);

        g.setFont (juce::Font (juce::FontOptions (13.5f, juce::Font::bold)));
        g.setColour (palette::textPrimary);
        g.drawText (rep.peerDisplayName, header.removeFromLeft (header.getWidth() - 110), juce::Justification::centredLeft, true);

        g.setFont (juce::Font (juce::FontOptions (11.5f, juce::Font::bold)));
        g.setColour (rep.isCompatible() ? palette::online : palette::warning);
        juce::String badge = rep.isCompatible()
                                 ? "Compatible"
                                 : (juce::String ((int) rep.missingPlugins.size()) + " missing");
        g.drawText (badge, header, juce::Justification::centredRight, false);

        if (rep.isCompatible())
        {
            g.setFont (juce::Font (juce::FontOptions (12.0f)));
            g.setColour (palette::textSecondary);
            g.drawText ("Has all plugins used in the latest version.", inner.removeFromTop (20), juce::Justification::centredLeft, true);
        }
        else
        {
            if (rep.flVersionMismatch.isNotEmpty())
            {
                auto row = inner.removeFromTop (22);
                g.setFont (juce::Font (juce::FontOptions (12.0f, juce::Font::bold)));
                g.setColour (palette::warning);
                g.drawText ("FL Version: " + rep.flVersionMismatch, row, juce::Justification::centredLeft, true);
            }
            for (const auto& mp : rep.missingPlugins)
            {
                auto row = inner.removeFromTop (22);
                g.setFont (juce::Font (juce::FontOptions (12.0f, juce::Font::bold)));
                g.setColour (palette::danger.brighter (0.25f));
                g.drawText ("Missing: " + mp.pluginName, row.removeFromLeft (row.getWidth() / 2), juce::Justification::centredLeft, true);

                g.setFont (juce::Font (juce::FontOptions (11.5f)));
                g.setColour (palette::textSecondary);
                g.drawText (mp.location, row, juce::Justification::centredRight, true);
            }
        }

        y += cardH + 10;
    }
}

// =============================================================================
// SetupCardBackdrop / SettingsCardBackdrop / UnpushedBanner
// =============================================================================

void FLintAudioProcessorEditor::SetupCardBackdrop::paint (juce::Graphics& g)
{
    g.fillAll (palette::bgDark);
    const int w = getWidth() - 20;

    auto drawCard = [&] (int topY, int h, const juce::String& title, const juce::String& subtitle)
    {
        juce::Rectangle<int> card (10, topY, w, h);
        g.setColour (palette::bgSurface);
        g.fillRoundedRectangle (card.toFloat(), 8.0f);
        g.setColour (palette::border);
        g.drawRoundedRectangle (card.toFloat().reduced (0.5f), 8.0f, 1.0f);

        g.setFont (juce::Font (juce::FontOptions (13.5f, juce::Font::bold)));
        g.setColour (palette::textPrimary);
        g.drawText (title, 22, topY + 10, w - 24, 18, juce::Justification::centredLeft, true);

        g.setFont (juce::Font (juce::FontOptions (11.5f)));
        g.setColour (palette::textMuted);
        g.drawText (subtitle, 22, topY + 28, w - 24, 16, juce::Justification::centredLeft, true);
    };

    drawCard (10,  156, "Create New Session", "Start a pure-P2P session and copy an invite ticket for collaborators");
    drawCard (178, 156, "Join Existing Session", "Paste a collaborator's invite ticket to sync and pull versions");
    drawCard (346, 156, "Bind Existing Local Session", "Attach this FL Studio project to a session already synced on this computer");
}

void FLintAudioProcessorEditor::SettingsCardBackdrop::paint (juce::Graphics& g)
{
    g.fillAll (palette::bgDark);
    const int w = getWidth() - 20;

    auto drawSection = [&] (int topY, int h, const juce::String& title)
    {
        juce::Rectangle<int> card (10, topY, w, h);
        g.setColour (palette::bgSurface);
        g.fillRoundedRectangle (card.toFloat(), 8.0f);
        g.setColour (palette::border);
        g.drawRoundedRectangle (card.toFloat().reduced (0.5f), 8.0f, 1.0f);

        g.setFont (juce::Font (juce::FontOptions (13.0f, juce::Font::bold)));
        g.setColour (palette::textPrimary);
        g.drawText (title, 22, topY + 10, w - 24, 18, juce::Justification::centredLeft, true);
    };

    const auto L = layoutFor (bound);
    drawSection (L.profile, 76, "Profile");
    if (L.sync >= 0)
        drawSection (L.sync, 116, "Sync & Disk Storage (Keep newest N versions)");
    if (L.sharing >= 0)
        drawSection (L.sharing, 138, "Sharing & Access Control");
    drawSection (L.about, 140, "About FLint");
    drawSection (L.thisComputer, 128, "This Computer");

    g.setFont (juce::Font (juce::FontOptions (11.5f)));
    g.setColour (palette::textSecondary);
    juce::String aboutText = "FLint plugin v" + juce::String (FLINT_VERSION_STRING);
    if (daemonVersionText.isNotEmpty())
        aboutText << text::spacedBullet << "Daemon " << daemonVersionText;
    aboutText << "\nFLint plugin is free software under the GNU AGPL v3, with NO WARRANTY.\n"
              << "Built with JUCE (AGPLv3). The separate flint-daemon is licensed under MIT.";
    g.drawFittedText (aboutText, 22, L.about + 26, w - 24, 62, juce::Justification::topLeft, 4);

    g.setColour (palette::textSecondary);
    g.drawText ("newest versions' files kept on this computer (0 = keep all)",
                22 + 72, L.thisComputer + 64, w - 24 - 72 - 76, 28, juce::Justification::centredLeft, true);
}

void FLintAudioProcessorEditor::UnpushedBanner::paint (juce::Graphics& g)
{
    if (lines.isEmpty())
        return;

    auto bounds = getLocalBounds().toFloat();
    g.setColour (palette::accent.withAlpha (0.14f));
    g.fillRoundedRectangle (bounds, 6.0f);
    g.setColour (palette::accent.withAlpha (0.65f));
    g.drawRoundedRectangle (bounds.reduced (0.5f), 6.0f, 1.0f);

    auto area = getLocalBounds().reduced (10, 6);
    g.setFont (juce::Font (juce::FontOptions (12.0f, juce::Font::bold)));
    g.setColour (palette::accent);
    g.drawText ("Unpushed changes detected on disk, ready to Push:", area.removeFromTop (18), juce::Justification::centredLeft, true);

    g.setFont (juce::Font (juce::FontOptions (11.5f)));
    g.setColour (palette::textPrimary);
    int show = juce::jmin (3, lines.size());
    for (int i = 0; i < show; ++i)
        g.drawText (text::bullet + " " + lines[i], area.removeFromTop (16), juce::Justification::centredLeft, true);
}

namespace
{
/** A question with two or three buttons, drawn inside FLint's window (flint::ChoiceOverlay).
    The callback gets 1 for the first button, 2 for the second, and 0 for the last one
    (Cancel) or Escape. */
void askChoice (juce::Component* parent, const juce::String& title, const juce::String& message,
                juce::MessageBoxIconType icon, const juce::StringArray& buttons,
                std::function<void (int)> onResult)
{
    if (parent == nullptr)
    {
        if (onResult)
            onResult (0);
        return;
    }
    const auto accent = icon == juce::MessageBoxIconType::WarningIcon ? palette::warning : palette::accent;
    flint::ChoiceOverlay::show (*parent, title, message, accent, buttons, std::move (onResult));
}

/** Open a project in FL Studio. On macOS this is the FL Studio running FLint, not the app
    macOS opens .flp files with: with two versions installed (say FL Studio 2024 and 2026), the
    default one would open a second FL Studio and the project would not be reloaded where the
    user works. On Windows FL Studio takes the file in its current window. */
bool openInFlStudio (const juce::File& flp)
{
   #if JUCE_MAC
    auto app = juce::File::getSpecialLocation (juce::File::hostApplicationPath);
    while (app != app.getParentDirectory() && ! app.hasFileExtension ("app"))
        app = app.getParentDirectory();
    if (app.hasFileExtension ("app") && app.isDirectory())
    {
        juce::ChildProcess launcher;
        // `open` hands the file to the app and returns at once; ChildProcess does not kill it.
        if (launcher.start (juce::StringArray { "/usr/bin/open", "-a", app.getFullPathName(),
                                            flp.getFullPathName() }, 0))
            return true;
    }
   #endif
    return flp.startAsProcess();
}
} // namespace

FLintAudioProcessorEditor::ActionBanner::ActionBanner()
{
    stylePrimaryButton (primary);
    styleSecondaryButton (secondary);
    // Copy the action before running it: it may call show() again, which replaces it.
    primary.onClick   = [this] { auto action = onPrimary;   if (action) action(); };
    secondary.onClick = [this] { auto action = onSecondary; if (action) action(); };
    addAndMakeVisible (primary);
    addChildComponent (secondary);
}

void FLintAudioProcessorEditor::ActionBanner::show (const juce::String& text, juce::Colour c,
                                                    const juce::String& primaryText, std::function<void()> primaryAction,
                                                    const juce::String& secondaryText, std::function<void()> secondaryAction)
{
    message = text;
    colour  = c;
    primary.setButtonText (primaryText);
    onPrimary = std::move (primaryAction);
    secondary.setButtonText (secondaryText);
    onSecondary = std::move (secondaryAction);
    secondary.setVisible (secondaryText.isNotEmpty());
    setVisible (true);
    resized();
    repaint();
}

juce::TextLayout FLintAudioProcessorEditor::ActionBanner::layoutFor (int width) const
{
    juce::AttributedString s;
    s.setText (message);
    s.setFont (juce::Font (juce::FontOptions (12.0f)));
    s.setColour (palette::textPrimary);
    s.setWordWrap (juce::AttributedString::byWord);
    juce::TextLayout layout;
    layout.createLayout (s, (float) juce::jmax (40, width - 20));
    return layout;
}

int FLintAudioProcessorEditor::ActionBanner::heightForWidth (int width) const
{
    const int textH = (int) std::ceil (layoutFor (width).getHeight());
    return 8 + juce::jmax (16, textH) + 6 + 24 + 8;
}

void FLintAudioProcessorEditor::ActionBanner::paint (juce::Graphics& g)
{
    auto bounds = getLocalBounds().toFloat();
    g.setColour (colour.withAlpha (0.14f));
    g.fillRoundedRectangle (bounds, 6.0f);
    g.setColour (colour.withAlpha (0.65f));
    g.drawRoundedRectangle (bounds.reduced (0.5f), 6.0f, 1.0f);

    auto layout = layoutFor (getWidth());
    layout.draw (g, juce::Rectangle<float> (10.0f, 8.0f, (float) getWidth() - 20.0f, layout.getHeight()));
}

void FLintAudioProcessorEditor::ActionBanner::resized()
{
    auto row = getLocalBounds().reduced (10, 8).removeFromBottom (24);
    auto widthOf = [] (juce::TextButton& b) { return juce::jmax (80, b.getBestWidthForHeight (24) + 8); };
    primary.setBounds (row.removeFromLeft (juce::jmin (row.getWidth(), widthOf (primary))));
    row.removeFromLeft (6);
    if (secondary.isVisible())
        secondary.setBounds (row.removeFromLeft (juce::jmin (row.getWidth(), widthOf (secondary))));
}

// =============================================================================
// FLintAudioProcessorEditor
// =============================================================================

FLintAudioProcessorEditor::FLintAudioProcessorEditor (FLintAudioProcessor& p)
    : AudioProcessorEditor (&p),
      audioProcessor (p),
      timelineList ({
          [this] (const SnapshotInfo& snap) { handlePull (snap.id); },
          [this] (const SnapshotInfo& snap) { handleOpenCopy (snap.id); },
          [this] (const SnapshotInfo& snap)
          {
              explicitParentId = (explicitParentId == snap.id) ? juce::String() : snap.id;
              // Rebuilding the timeline deletes the card whose button is still handling this
              // click, so do it after the click returns.
              juce::MessageManager::callAsync ([sp = safeThis]
              {
                  if (sp == nullptr) return;
                  sp->updateTimelineView();
                  sp->resized();
              });
          },
          [this] (const SnapshotInfo& snap, float seekNorm, bool fromPlayBtn)
          {
              handleAuditionSnapshot (snap, seekNorm, fromPlayBtn);
          }
      })
{
    setLookAndFeel (&lookAndFeel);
    setResizable (true, true);
    setResizeLimits (460, 420, 980, 980);
    {
        // Fit the screen: FL Studio's detached plugin window does not shrink the editor, it
        // cuts it off (testing log #12). Leave room for FL Studio's window title and borders.
        int height = 680;
        if (const auto* display = juce::Desktop::getInstance().getDisplays().getPrimaryDisplay())
            height = juce::jlimit (420, 680, display->userArea.getHeight() - 140);
        setSize (540, height);
    }

    // Header buttons
    styleSecondaryButton (roleButton);
    roleButton.setTooltip ("Toggle plugin role saved in this project (Master vs Track)");
    roleButton.onClick = [this]()
    {
        auto next = (audioProcessor.getPluginRole() == FLintAudioProcessor::PluginRole::Master)
                        ? FLintAudioProcessor::PluginRole::Track
                        : FLintAudioProcessor::PluginRole::Master;
        audioProcessor.setPluginRole (next);
        updateHeaderAndVisibility();
    };
    addAndMakeVisible (roleButton);

    styleSecondaryButton (retryConnButton);
    retryConnButton.onClick = [this]() { audioProcessor.getDaemonClient().reconnectNow(); };
    addAndMakeVisible (retryConnButton);

    stylePrimaryButton (copyTicketBtn);
    copyTicketBtn.onClick = [this]() { handleShare (false); };
    addAndMakeVisible (copyTicketBtn);

    styleSecondaryButton (unlinkBtn);
    unlinkBtn.setTooltip ("Unbind this instance to switch or create another session");
    unlinkBtn.onClick = [this]()
    {
        audioProcessor.unbindSession();
        sessionState.reset();
        clearActiveJob();
        downloadStatus.clear();
        explicitParentId.clear();
        unpushedDiffLines.clear();
        projectStatus.reset();
        hiddenNewVersionId.clear();
        foreignBannerDismissed = false;
        updateHeaderAndVisibility();
        refreshSessionsList();
        refreshLinkableBindings();
    };
    addAndMakeVisible (unlinkBtn);

    styleSecondaryButton (setupSettingsBtn);
    setupSettingsBtn.setTooltip ("Display name, start at login, logs and version, before you create or join a session");
    setupSettingsBtn.onClick = [this]()
    {
        showSettingsOverSetup = ! showSettingsOverSetup;
        updateHeaderAndVisibility();
    };
    addChildComponent (setupSettingsBtn);

    addAndMakeVisible (presenceStrip);

    // Toast / Foreign binding buttons
    stylePrimaryButton (openInFlBtn);
    openInFlBtn.onClick = [this]()
    {
        if (lastPulledFlpPath.isNotEmpty())
            openInFlStudio (juce::File (lastPulledFlpPath));
    };
    addChildComponent (openInFlBtn);

    styleSecondaryButton (showInFolderBtn);
    showInFolderBtn.onClick = [this]()
    {
        if (lastPulledFlpPath.isNotEmpty())
            juce::File (lastPulledFlpPath).revealToUser();
        else if (lastPulledDir.isNotEmpty())
            juce::File (lastPulledDir).revealToUser();
    };
    addChildComponent (showInFolderBtn);

    styleSecondaryButton (dismissToastBtn);
    dismissToastBtn.onClick = [this]() { clearToast(); };
    addChildComponent (dismissToastBtn);

    stylePrimaryButton (foreignJoinBtn);
    foreignJoinBtn.onClick = [this]()
    {
        // A project FLint already knows on this computer (e.g. pulled as a copy): link to it.
        if (! linkableBindings.empty())
        {
            handleLinkMenu();
            return;
        }
        foreignBannerDismissed = true;
        joinTicketEditor.grabKeyboardFocus();
        updateBanners();
        resized();
        repaint();
    };
    addChildComponent (foreignJoinBtn);

    styleSecondaryButton (foreignDismissBtn);
    foreignDismissBtn.onClick = [this]()
    {
        audioProcessor.unbindSession();
        clearActiveJob();
        foreignBannerDismissed = false;
        updateHeaderAndVisibility();
    };
    addChildComponent (foreignDismissBtn);

    // -------------------------------------------------------------------------
    // Setup View (unbound)
    // -------------------------------------------------------------------------
    createNameEditor.setTextToShowWhenEmpty ("Session name (e.g. Midnight Drive)", palette::textMuted);
    createFlpEditor.setTextToShowWhenEmpty ("Path to project .flp or .zip", palette::textMuted);
    styleSecondaryButton (createBrowseBtn);
    stylePrimaryButton (createSubmitBtn);

    createBrowseBtn.onClick = [this]()
    {
        fileChooser = std::make_unique<juce::FileChooser> ("Select FL Studio Project", juce::File(), "*.flp;*.zip");
        fileChooser->launchAsync (juce::FileBrowserComponent::openMode | juce::FileBrowserComponent::canSelectFiles,
                                  [sp = safeThis] (const juce::FileChooser& fc)
                                  {
                                      if (sp == nullptr) return;
                                      auto f = fc.getResult();
                                      if (f.existsAsFile())
                                      {
                                          sp->createFlpEditor.setText (f.getFullPathName());
                                          if (sp->createNameEditor.getText().trim().isEmpty())
                                              sp->createNameEditor.setText (f.getFileNameWithoutExtension());
                                      }
                                  });
    };
    createSubmitBtn.onClick = [this]() { handleCreateSession(); };

    joinTicketEditor.setTextToShowWhenEmpty ("Paste invite ticket (flint1... / doc...)", palette::textMuted);
    joinFolderEditor.setTextToShowWhenEmpty ("Optional: local pull folder (defaults to Documents/FLint)", palette::textMuted);
    styleSecondaryButton (joinBrowseBtn);
    stylePrimaryButton (joinSubmitBtn);

    joinBrowseBtn.onClick = [this]()
    {
        fileChooser = std::make_unique<juce::FileChooser> ("Choose Pull Destination Folder", juce::File());
        fileChooser->launchAsync (juce::FileBrowserComponent::openMode | juce::FileBrowserComponent::canSelectDirectories,
                                  [sp = safeThis] (const juce::FileChooser& fc)
                                  {
                                      if (sp == nullptr) return;
                                      auto f = fc.getResult();
                                      if (f.isDirectory())
                                          sp->joinFolderEditor.setText (f.getFullPathName());
                                  });
    };
    joinSubmitBtn.onClick = [this]() { handleJoinSession(); };

    existingSessionBox.setTextWhenNothingSelected ("Select an existing session on this machine...");
    existingFlpEditor.setTextToShowWhenEmpty ("Path to project .flp or .zip", palette::textMuted);
    styleSecondaryButton (existingBrowseBtn);
    styleSecondaryButton (existingBindBtn);

    existingBrowseBtn.onClick = [this]()
    {
        fileChooser = std::make_unique<juce::FileChooser> ("Select FL Studio Project", juce::File(), "*.flp;*.zip");
        fileChooser->launchAsync (juce::FileBrowserComponent::openMode | juce::FileBrowserComponent::canSelectFiles,
                                  [sp = safeThis] (const juce::FileChooser& fc)
                                  {
                                      if (sp == nullptr) return;
                                      auto f = fc.getResult();
                                      if (f.existsAsFile())
                                          sp->existingFlpEditor.setText (f.getFullPathName());
                                  });
    };
    existingBindBtn.onClick = [this]() { handleBindExistingSession(); };

    for (auto* c : std::initializer_list<juce::Component*> {
             &createNameEditor, &createFlpEditor, &createBrowseBtn, &createSubmitBtn,
             &joinTicketEditor, &joinFolderEditor, &joinBrowseBtn, &joinSubmitBtn,
             &existingSessionBox, &existingFlpEditor, &existingBrowseBtn, &existingBindBtn })
        setupContent.addAndMakeVisible (c);

    setupViewport.setViewedComponent (&setupContent, false);
    setupViewport.setScrollBarsShown (true, false);
    addChildComponent (setupViewport);

    // -------------------------------------------------------------------------
    // Tab 1: Timeline
    // -------------------------------------------------------------------------
    flpPathEditor.setTextToShowWhenEmpty ("Select your project .flp to push...", palette::textMuted);
    flpPathEditor.onReturnKey = [this]()
    {
        audioProcessor.updateBoundFlpPath (flpPathEditor.getText().trim());
        updateTimelineView();
    };
    flpPathEditor.onFocusLost = [this]()
    {
        audioProcessor.updateBoundFlpPath (flpPathEditor.getText().trim());
        updateTimelineView();
    };
    styleSecondaryButton (flpBrowseBtn);
    flpBrowseBtn.onClick = [this]()
    {
        fileChooser = std::make_unique<juce::FileChooser> ("Select FL Studio Project", juce::File (flpPathEditor.getText()), "*.flp;*.zip");
        fileChooser->launchAsync (juce::FileBrowserComponent::openMode | juce::FileBrowserComponent::canSelectFiles,
                                  [sp = safeThis] (const juce::FileChooser& fc)
                                  {
                                      if (sp == nullptr) return;
                                      auto f = fc.getResult();
                                      if (f.existsAsFile())
                                      {
                                          sp->flpPathEditor.setText (f.getFullPathName());
                                          sp->audioProcessor.updateBoundFlpPath (f.getFullPathName());
                                          sp->updateTimelineView();
                                      }
                                  });
    };

    styleSecondaryButton (backupsBtn);
    backupsBtn.setTooltip ("Restore one of the last 20 versions of this project file that Pull or Restore replaced");
    backupsBtn.onClick = [this]() { handleBackupsMenu(); };

    pushNoteEditor.setTextToShowWhenEmpty ("What changed? (optional push note)", palette::textMuted);
    pushNoteEditor.onReturnKey = [this]() { handlePush(); };

    styleSecondaryButton (clearBaseBtn);
    clearBaseBtn.onClick = [this]()
    {
        explicitParentId.clear();
        updateTimelineView();
        resized();
    };

    stylePrimaryButton (pushBtn);
    pushBtn.onClick = [this]() { handlePush(); };

    // Phase 5: Bar-synced preview capture controls
    captureBarsBox.addItem ("4 bars", 4);
    captureBarsBox.addItem ("8 bars", 8);
    captureBarsBox.addItem ("16 bars", 16);
    captureBarsBox.addItem ("Until Stop", 100);
    captureBarsBox.setSelectedId (8, juce::dontSendNotification);
    captureBarsBox.setTooltip ("Length of bar-synced audio preview to record");

    styleSecondaryButton (recPreviewBtn);
    recPreviewBtn.setTooltip ("Arm bar-synced preview capture (waits for next bar in FL Studio)");
    recPreviewBtn.onClick = [this]() { handleRecordPreviewToggle(); };

    capturedWaveform.onSeekOrPlay = [this] (float norm) { handleAuditionCapturedPreview (norm); };

    styleDangerButton (discardPreviewBtn);
    discardPreviewBtn.setTooltip ("Discard captured preview");
    discardPreviewBtn.onClick = [this]()
    {
        if (audioProcessor.getAuditionPlayer().getStatus().snapshotId == "__local_capture__")
            audioProcessor.getAuditionPlayer().stop();
        audioProcessor.getCaptureEngine().clear();
        updateCaptureUiState();
        resized();
    };

    captureStatusLabel.setFont (juce::Font (juce::FontOptions (11.5f)));
    captureStatusLabel.setColour (juce::Label::textColourId, palette::textSecondary);
    captureStatusLabel.setJustificationType (juce::Justification::centredLeft);

    // Phase 5: Loudness-matched A/B audition footer bar
    auditionLabel.setFont (juce::Font (juce::FontOptions (11.5f, juce::Font::bold)));
    auditionLabel.setColour (juce::Label::textColourId, palette::textPrimary);
    auditionLabel.setJustificationType (juce::Justification::centredLeft);

    stylePrimaryButton (auditionPlayPauseBtn);
    auditionPlayPauseBtn.onClick = [this]() { audioProcessor.getAuditionPlayer().togglePlayPause(); };

    styleSecondaryButton (auditionStopBtn);
    auditionStopBtn.onClick = [this]() { audioProcessor.getAuditionPlayer().stop(); };

    loudnessMatchToggle.setToggleState (audioProcessor.getAuditionPlayer().isLoudnessMatchEnabled(), juce::dontSendNotification);
    loudnessMatchToggle.setTooltip ("On: every version plays at the same loudness (-14 dB RMS), so you compare the mix, "
                                    "not the level. Turn it off to hear how loud each version really is.");
    const juce::String routingTip = "Previews play through FL Studio's Master after FLint, with the project muted: "
                                    "effects after FLint's slot and the Master fader change what you hear. "
                                    "Put FLint in the last Master slot to hear previews as they were recorded.";
    auditionPlayPauseBtn.setTooltip (routingTip);
    auditionLabel.setTooltip (routingTip);
    loudnessMatchToggle.onClick = [this]()
    {
        audioProcessor.getAuditionPlayer().setLoudnessMatchEnabled (loudnessMatchToggle.getToggleState());
    };

    auditionBar.addAndMakeVisible (auditionLabel);
    auditionBar.addAndMakeVisible (auditionPlayPauseBtn);
    auditionBar.addAndMakeVisible (auditionStopBtn);
    auditionBar.addAndMakeVisible (loudnessMatchToggle);

    timelineTab.addAndMakeVisible (flpPathEditor);
    timelineTab.addAndMakeVisible (flpBrowseBtn);
    timelineTab.addChildComponent (backupsBtn);
    timelineTab.addChildComponent (unpushedBanner);
    timelineTab.addAndMakeVisible (pushNoteEditor);
    timelineTab.addChildComponent (clearBaseBtn);
    timelineTab.addAndMakeVisible (pushBtn);
    timelineTab.addAndMakeVisible (captureBarsBox);
    timelineTab.addAndMakeVisible (recPreviewBtn);
    timelineTab.addChildComponent (capturedWaveform);
    timelineTab.addChildComponent (discardPreviewBtn);
    timelineTab.addChildComponent (captureStatusLabel);
    timelineTab.addChildComponent (auditionBar);

    timelineViewport.setViewedComponent (&timelineList, false);
    timelineViewport.setScrollBarsShown (true, false);
    timelineTab.addAndMakeVisible (timelineViewport);

    audioProcessor.getCaptureEngine().setOnCaptureComplete ([sp = safeThis] (CapturedPreview preview)
    {
        if (sp == nullptr) return;
        sp->capturedWaveform.setPeaks (preview.peaks);
        sp->updateCaptureUiState();
        sp->resized();
        sp->setToast ("Preview recorded (" + juce::String (preview.durationSecs, 1) + "s, "
                          + juce::String (preview.rmsDb, 1) + " dBFS). Click the waveform to audition it, or Push to attach it.",
                      palette::online);
    });

    // -------------------------------------------------------------------------
    // Tab 2: Compatibility
    // -------------------------------------------------------------------------
    compatViewport.setViewedComponent (&compatContent, false);
    compatViewport.setScrollBarsShown (true, false);
    compatTab.addAndMakeVisible (compatViewport);

    // -------------------------------------------------------------------------
    // Tab 3: Settings & About
    // -------------------------------------------------------------------------
    displayNameEditor.setTextToShowWhenEmpty ("Your producer display name", palette::textMuted);
    stylePrimaryButton (saveNameBtn);
    saveNameBtn.onClick = [this]() { handleSaveProfile(); };

    styleSecondaryButton (syncLatestBtn);
    syncLatestBtn.onClick = [this]() { handleSync (false); };
    styleSecondaryButton (syncAllBtn);
    syncAllBtn.onClick = [this]() { handleSync (true); };

    pruneKeepEditor.setText ("20");
    pruneKeepEditor.setInputRestrictions (4, "0123456789");
    styleSecondaryButton (pruneDryBtn);
    pruneDryBtn.onClick = [this]() { handlePrune (true); };
    styleSecondaryButton (pruneNowBtn);
    pruneNowBtn.onClick = [this]() { handlePrune (false); };

    styleSecondaryButton (shareWriteBtn);
    shareWriteBtn.onClick = [this]() { handleShare (false); };
    styleSecondaryButton (shareReadBtn);
    shareReadBtn.onClick = [this]() { handleShare (true); };
    styleDangerButton (rotateBtn);
    rotateBtn.onClick = [this]() { handleRotate(); };

    styleSecondaryButton (sourceLinkBtn);
    sourceLinkBtn.onClick = []()
    {
        juce::URL ("https://github.com/shrihari808/FLint").launchInDefaultBrowser();
    };

    autoStartToggle.setTooltip ("Starts the FLint daemon at login so collaborators' new versions download "
                                "even when FL Studio is closed. No admin rights needed.");
    autoStartToggle.onClick = [this]()
    {
        const bool wanted = autoStartToggle.getToggleState();
        audioProcessor.getDaemonClient().putSettings (std::nullopt, wanted,
                                                      [sp = safeThis, wanted] (DaemonClient::Result<DaemonSettings> res)
        {
            if (sp == nullptr)
                return;
            if (! res.ok)
            {
                sp->setToast ("Could not change start-at-login: " + res.error.message, palette::danger);
                sp->refreshDaemonSettings();
                return;
            }
            sp->applyDaemonSettings (res.value);
            sp->setToast (wanted ? "FLint will start when you log in." : "FLint will no longer start at login.",
                          palette::online);
        });
    };

    autoPruneEditor.setInputRestrictions (4, "0123456789");
    autoPruneEditor.setTooltip ("After each push and each new version from a collaborator, only the newest N "
                                "versions' files stay on this computer. History is never deleted.");
    styleSecondaryButton (autoPruneApplyBtn);
    autoPruneApplyBtn.onClick = [this]()
    {
        const int keep = juce::jmax (0, autoPruneEditor.getText().getIntValue());
        audioProcessor.getDaemonClient().putSettings (keep, std::nullopt,
                                                      [sp = safeThis, keep] (DaemonClient::Result<DaemonSettings> res)
        {
            if (sp == nullptr)
                return;
            if (! res.ok)
            {
                sp->setToast ("Could not save: " + res.error.message, palette::danger);
                return;
            }
            sp->applyDaemonSettings (res.value);
            sp->setToast (keep == 0 ? juce::String ("Automatic pruning is off.")
                                    : "Keeping the newest " + juce::String (keep) + " versions' files.",
                          palette::online);
        });
    };

    styleSecondaryButton (openLogsBtn);
    openLogsBtn.onClick = [this]()
    {
        juce::File dir (logDirPath);
        if (logDirPath.isNotEmpty() && dir.isDirectory())
            dir.startAsProcess();
        else
            setToast ("Log folder not found yet (is the daemon running?)", palette::warning);
    };

    for (auto* c : std::initializer_list<juce::Component*> {
             &displayNameEditor, &saveNameBtn,
             &syncLatestBtn, &syncAllBtn, &pruneKeepEditor, &pruneDryBtn, &pruneNowBtn,
             &hideIpToggle, &shareWriteBtn, &shareReadBtn, &rotateBtn, &sourceLinkBtn,
             &autoStartToggle, &autoPruneEditor, &autoPruneApplyBtn, &openLogsBtn })
        settingsContent.addAndMakeVisible (c);

    settingsViewport.setViewedComponent (&settingsContent, false);
    settingsViewport.setScrollBarsShown (true, false);
    settingsTab.addAndMakeVisible (settingsViewport);

    tabs.setTabBarDepth (34);
    tabs.addTab ("Timeline", palette::bgDark, &timelineTab, false);
    tabs.addTab ("Compatibility", palette::bgDark, &compatTab, false);
    tabs.addTab ("Settings", palette::bgDark, &settingsTab, false);
    addChildComponent (tabs);

    for (auto* b : { &undoneBanner, &reloadBanner, &copyBanner, &newVersionBanner, &linkBanner })
        addChildComponent (b);

    // Wire listeners
    audioProcessor.addChangeListener (this);
    auto& client = audioProcessor.getDaemonClient();
    client.addListener (this);
    connState  = client.getConnectionState();
    connDetail = client.getConnectionDetail();

    updateHeaderAndVisibility();
    updateCaptureUiState();
    if (connState == DaemonClient::ConnectionState::Connected)
        refreshAllFromDaemon();

    startTimerHz (15); // Lightweight UI refresh for transport, capture timer, and waveform playhead
}

FLintAudioProcessorEditor::~FLintAudioProcessorEditor()
{
    stopTimer();
    audioProcessor.getCaptureEngine().setOnCaptureComplete (nullptr);
    audioProcessor.removeChangeListener (this);
    audioProcessor.getDaemonClient().removeListener (this);
    setLookAndFeel (nullptr);
}

// =============================================================================
// Listeners & Timer
// =============================================================================

void FLintAudioProcessorEditor::timerCallback()
{
    // Run a coalesced session refresh once it is due (see refreshSessionState()).
    if (sessionRefreshPending
        && (int) (juce::Time::getMillisecondCounter() - sessionRefreshDueMs) >= 0)
        refreshSessionStateNow();

    // Repaint compact top header bar for live BPM/bar display.
    repaint (0, 0, getWidth(), 44);

    // Update capture button/label while armed or recording
    auto capState = audioProcessor.getCaptureEngine().getState();
    if (capState == AudioCaptureEngine::State::Armed
        || capState == AudioCaptureEngine::State::Recording
        || capState == AudioCaptureEngine::State::Finalizing)
    {
        updateCaptureUiState();
    }

    // Update waveform playheads & A/B audition footer bar
    auto aud = audioProcessor.getAuditionPlayer().getStatus();
    timelineList.updateAuditionPlayback (aud.snapshotId, aud.playing, aud.loading, aud.normalizedPos);

    const bool isLocalCapture = (aud.snapshotId == "__local_capture__");
    capturedWaveform.setPlaybackState (isLocalCapture, isLocalCapture && aud.playing, isLocalCapture ? aud.normalizedPos : 0.0f);

    const bool showBar = aud.loading || aud.playing || (aud.durationSecs > 0.0 && aud.snapshotId.isNotEmpty());
    if (auditionBar.isVisible() != showBar)
    {
        auditionBar.setVisible (showBar);
        resized();
    }

    if (showBar)
    {
        auto fmtTime = [] (double secs) -> juce::String
        {
            int s = juce::jmax (0, (int) std::floor (secs));
            return juce::String (s / 60) + ":" + juce::String (s % 60).paddedLeft ('0', 2);
        };

        juce::String lbl = aud.loading
                               ? ("Loading preview " + aud.label + "...")
                               : (aud.label + "   " + fmtTime (aud.positionSecs) + " / " + fmtTime (aud.durationSecs));
        if (! aud.loading && aud.loudnessMatched && aud.measuredRmsDb > -90.0f)
        {
            juce::String sign = (aud.appliedGainDb >= 0.0f) ? "+" : "";
            lbl << "   (level matched " << sign << juce::String (aud.appliedGainDb, 1) << " dB)";
        }
        auditionLabel.setText (lbl, juce::dontSendNotification);
        auditionPlayPauseBtn.setButtonText (aud.playing ? "Pause" : "Play");
    }
}

void FLintAudioProcessorEditor::changeListenerCallback (juce::ChangeBroadcaster*)
{
    // A different session (bind, rotate, rejoin): the old one's download status no longer applies.
    auto binding = audioProcessor.getLocalBinding();
    const juce::String sid = binding.has_value() ? binding->sessionId : juce::String();
    if (sid != lastBoundSessionId)
    {
        lastBoundSessionId = sid;
        downloadStatus.clear();
    }
    updateHeaderAndVisibility();
    if (connState == DaemonClient::ConnectionState::Connected)
        refreshSessionState();
}

void FLintAudioProcessorEditor::daemonConnectionChanged (DaemonClient::ConnectionState state,
                                                         const juce::String& detail)
{
    connState  = state;
    connDetail = detail;
    if (state != DaemonClient::ConnectionState::Connected)
        downloadStatus.clear(); // its "finished" event can't arrive while disconnected
    updateHeaderAndVisibility();

    if (state == DaemonClient::ConnectionState::Connected)
    {
        refreshAllFromDaemon();
        recheckActiveJob();
    }
}

void FLintAudioProcessorEditor::daemonEventReceived (const DaemonEvent& event)
{
    auto binding = audioProcessor.getLocalBinding();
    const juce::String mySessionId = binding.has_value() ? binding->sessionId : juce::String();

    switch (event.type)
    {
        case DaemonEvent::Type::PeerPresence:
            if (mySessionId.isNotEmpty() && event.sessionId == mySessionId && ! sessionState.has_value())
            {
                refreshSessionState();
            }
            else if (mySessionId.isNotEmpty() && event.sessionId == mySessionId)
            {
                bool found = false;
                for (auto& p : sessionState->peers)
                {
                    if (p.nodeId == event.nodeId)
                    {
                        p.online  = event.online;
                        p.syncing = event.syncing;
                        if (event.displayName.isNotEmpty())
                            p.displayName = event.displayName;
                        found = true;
                        break;
                    }
                }
                // Show the change at once, then refresh the whole state: a new peer, or a peer
                // whose profile changed, also changes the Compatibility tab.
                if (found)
                    presenceStrip.setPeers (sessionState->peers);
                refreshSessionState();
            }
            break;

        case DaemonEvent::Type::SnapshotReceived:
            if (mySessionId.isNotEmpty() && event.sessionId == mySessionId)
            {
                if (event.remote)
                    setToast ("New version arrived from a collaborator!", palette::branchCyan);
                refreshSessionState();
            }
            break;

        case DaemonEvent::Type::SyncProgress:
            if (mySessionId.isNotEmpty() && event.sessionId == mySessionId)
            {
                if (event.finished)
                {
                    downloadStatus.clear();
                }
                else
                {
                    static const juce::String dot (juce::CharPointer_UTF8 (" \xc2\xb7 "));
                    const double mb = (double) event.bytesDone / (1024.0 * 1024.0);
                    downloadStatus = "Downloading " + juce::String (event.files)
                                     + (event.files == 1 ? " file" : " files");
                    if (event.bytesDone > 0)
                        downloadStatus << dot << juce::String (mb, 1) << " MB";
                }
                repaint();
            }
            break;

        case DaemonEvent::Type::CommentAdded:
        case DaemonEvent::Type::CrateItemAdded:
            if (mySessionId.isNotEmpty() && event.sessionId == mySessionId)
                refreshSessionState();
            break;

        case DaemonEvent::Type::FlpModifiedOnDisk:
        {
            // Newer daemons name the binding; several FLint instances can share one session.
            const bool mine = event.bindingId.isNotEmpty()
                                ? event.bindingId == audioProcessor.getBindingId()
                                : (mySessionId.isNotEmpty() && event.sessionId == mySessionId);
            if (mine)
            {
                showUnpushedChanges (event.diffSummary);
                if (projectStatus.has_value() && projectStatus->reloadRequired.active)
                    refreshProjectStatus(); // the save may have been the reload
            }
            break;
        }

        case DaemonEvent::Type::PullOverwritten:
        case DaemonEvent::Type::ProjectCopyDetected:
            // The processor keeps these (they must outlive this window) and tells us through
            // its change message. The project status changed too.
            refreshProjectStatus();
            break;

        case DaemonEvent::Type::SessionsChanged:
            refreshSessionsList();
            refreshLinkableBindings();
            if (mySessionId.isNotEmpty())
                refreshSessionState();
            break;

        case DaemonEvent::Type::EventsDropped:
            downloadStatus.clear();
            refreshAllFromDaemon();
            recheckActiveJob(); // its "finished" event may have been among the dropped ones
            break;

        case DaemonEvent::Type::JobUpdated:
            if (event.job.has_value())
                handleJobFinished (*event.job);
            break;

        default:
            break;
    }
}

// =============================================================================
// Jobs (push / pull / sync / join run in the daemon and report back by job id)
// =============================================================================

bool FLintAudioProcessorEditor::isJobBusy() const
{
    return jobRequestPending || activeJobId.isNotEmpty();
}

void FLintAudioProcessorEditor::beginJobRequest()
{
    jobRequestPending = true;
    updateJobUiState();
}

void FLintAudioProcessorEditor::jobRequestFailed()
{
    jobRequestPending = false;
    pendingWorkingCopyPull = false;
    pullAfterPushSnapshotId.clear();
    updateJobUiState();
}

void FLintAudioProcessorEditor::setActiveJob (const juce::String& jobId)
{
    jobRequestPending = false;
    activeJobId = jobId;
    updateJobUiState();
    // The daemon starts the job before it answers with the id, so a fast job can finish (and
    // send its event) before we know which id to listen for. Ask once to catch that case.
    recheckActiveJob();
}

void FLintAudioProcessorEditor::recheckActiveJob()
{
    if (activeJobId.isEmpty())
        return;

    audioProcessor.getDaemonClient().getJob (activeJobId, [sp = safeThis, id = activeJobId] (DaemonClient::Result<JobInfo> res)
    {
        if (sp == nullptr || sp->activeJobId != id)
            return;
        if (res.ok)
        {
            sp->handleJobFinished (res.value);
        }
        else if (res.error.code == "not_found")
        {
            // The daemon restarted and forgot the job: stop waiting for it.
            sp->clearActiveJob();
            sp->setToast ("FLint restarted while a job was running. Check the timeline and try again if needed.",
                          palette::warning);
        }
    });
}

void FLintAudioProcessorEditor::clearActiveJob()
{
    activeJobId.clear();
    jobRequestPending = false;
    pendingWorkingCopyPull = false;
    pullAfterPushSnapshotId.clear();
    updateJobUiState();
}

void FLintAudioProcessorEditor::updateJobUiState()
{
    const bool connected = (connState == DaemonClient::ConnectionState::Connected);
    const bool writable  = ! sessionState.has_value() || sessionState->session.writable;
    const bool idle      = ! isJobBusy();

    pushBtn.setEnabled (connected && writable && idle);
    syncLatestBtn.setEnabled (connected && idle);
    syncAllBtn.setEnabled (connected && idle);
    timelineList.setActionsEnabled (connected && idle);
}

void FLintAudioProcessorEditor::handleJobFinished (const JobInfo& job)
{
    if (job.jobId.isEmpty() || job.jobId != activeJobId || job.status == "running")
        return;

    const bool workingCopy   = pendingWorkingCopyPull;
    const auto pullAfterPush = pullAfterPushSnapshotId;
    clearActiveJob();

    if (job.status == "failed")
    {
        juce::String msg = job.kind.toUpperCase() + " failed: " + job.error.message;
        if (job.kind == "push" && pullAfterPush.isNotEmpty())
            msg << ". Nothing was pulled.";
        setToast (msg, palette::danger);
        return;
    }
    if (job.status != "succeeded")
        return;

    if (job.kind == "push" && job.pushResult.has_value())
    {
        const auto& pr = *job.pushResult;
        unpushedDiffLines.clear();
        unpushedBanner.lines.clear();
        unpushedBanner.setVisible (false);
        explicitParentId.clear();
        if (audioProcessor.getCaptureEngine().getState() == AudioCaptureEngine::State::Ready)
        {
            if (audioProcessor.getAuditionPlayer().getStatus().snapshotId == "__local_capture__")
                audioProcessor.getAuditionPlayer().stop();
            audioProcessor.getCaptureEngine().clear();
            updateCaptureUiState();
        }
        if (pr.divergedFromLatest)
        {
            setToast ("Parallel branch created: someone pushed while you worked on an older base. Both versions are kept; Pull the one you want to continue from.",
                      palette::branchCyan);
        }
        else
        {
            juce::String msg = "Pushed #" + pr.snapshot.id.substring (0, 8)
                               + " (" + juce::String (pr.newBlobs) + " new, "
                               + juce::String (pr.reusedBlobs) + " reused)";
            if (! pr.missingSamples.isEmpty())
                msg << text::spacedBullet << pr.missingSamples.size() << " sample(s) missing";
            setToast (msg, pr.missingSamples.isEmpty() ? palette::online : palette::warning);
        }
        refreshSessionState();
        if (pullAfterPush.isNotEmpty())
            startWorkingCopyPull (pullAfterPush); // "Push mine first": now pull what was asked for
    }
    else if (job.kind == "pull" && job.pullResult.has_value())
    {
        const auto& pull   = *job.pullResult;
        const auto shortId = "#" + pull.snapshot.id.substring (0, 8);

        if (workingCopy)
        {
            auto binding = audioProcessor.getLocalBinding();
            if (binding.has_value() && pull.flpPath.isNotEmpty()
                && (binding->flpPath.isEmpty() || juce::File (binding->flpPath) != juce::File (pull.flpPath)))
            {
                audioProcessor.updateBoundFlpPath (pull.flpPath);
                flpPathEditor.setText (pull.flpPath, false);
            }
            explicitParentId.clear();
            audioProcessor.clearUndonePull();
            showUnpushedChanges ({});

            juce::String msg = pull.inPlace ? "Your project now has " + shortId + "."
                                            : "Downloaded " + shortId + " as " + juce::File (pull.flpPath).getFileName() + ".";
            msg << " " << pull.filesWritten << " file(s) written";
            if (pull.reusedLocalSamples > 0)
                msg << ", " << pull.reusedLocalSamples << " sample(s) already on this computer";
            msg << ".";
            setToast (msg, palette::online);
            refreshSessionState();
        }
        else
        {
            lastPulledFlpPath = pull.flpPath;
            lastPulledDir     = pull.outputDir;
            setToast ("Opened a copy of " + shortId + " in a new folder (" + juce::String (pull.filesWritten)
                          + " files). Your project was not changed.",
                      palette::online, true);
        }
        updateTimelineView();
    }
    else if (job.kind == "sync" && job.syncResult.has_value())
    {
        const auto& sr = *job.syncResult;
        juce::String msg = "Synced: " + juce::String (sr.downloaded) + " downloaded, "
                           + juce::String (sr.alreadyLocal) + " already local";
        if (! sr.unavailable.isEmpty())
            msg << " (" << sr.unavailable.size() << " unavailable, peer offline)";
        setToast (msg, sr.unavailable.isEmpty() ? palette::online : palette::warning);
    }
    else if (job.kind == "join")
    {
        setToast ("Joined session (" + juce::String (job.joinSnapshotsSynced) + " version(s) synced)", palette::online);
        refreshSessionsList();
        refreshSessionState();
    }
}

// =============================================================================
// Daemon Requests
// =============================================================================

void FLintAudioProcessorEditor::refreshAllFromDaemon()
{
    refreshProfile();
    refreshDaemonSettings();
    refreshSessionsList();
    refreshLinkableBindings();
    refreshSessionState();
}

void FLintAudioProcessorEditor::refreshProfile()
{
    audioProcessor.getDaemonClient().getProfile ([sp = safeThis] (DaemonClient::Result<ProfileInfo> res)
    {
        if (sp == nullptr || ! res.ok)
            return;
        sp->profile = res.value;
        if (! sp->displayNameEditor.hasKeyboardFocus (true))
            sp->displayNameEditor.setText (res.value.displayName, false);
    });
}

void FLintAudioProcessorEditor::refreshDaemonSettings()
{
    audioProcessor.getDaemonClient().getSettings ([sp = safeThis] (DaemonClient::Result<DaemonSettings> res)
    {
        if (sp != nullptr && res.ok)
            sp->applyDaemonSettings (res.value);
    });
}

void FLintAudioProcessorEditor::applyDaemonSettings (const DaemonSettings& s)
{
    autoStartToggle.setToggleState (s.autoStart, juce::dontSendNotification);
    autoStartToggle.setEnabled (s.autoStartSupported);
    if (! autoPruneEditor.hasKeyboardFocus (true))
        autoPruneEditor.setText (juce::String (s.autoPruneKeep), false);
    logDirPath = s.logDir;
    openLogsBtn.setEnabled (logDirPath.isNotEmpty());
}

void FLintAudioProcessorEditor::refreshSessionsList()
{
    audioProcessor.getDaemonClient().listSessions ([sp = safeThis] (DaemonClient::Result<std::vector<SessionSummary>> res)
    {
        if (sp == nullptr || ! res.ok)
            return;
        sp->availableSessions = std::move (res.value);
        sp->existingSessionBox.clear (juce::dontSendNotification);
        int id = 1;
        for (const auto& s : sp->availableSessions)
            sp->existingSessionBox.addItem (s.displayTitle() + " (" + s.sessionId.substring (0, 8) + ")", id++);
    });
}

void FLintAudioProcessorEditor::showUnpushedChanges (const juce::StringArray& lines)
{
    unpushedDiffLines    = lines;
    unpushedBanner.lines = unpushedDiffLines;
    unpushedBanner.setVisible (! unpushedDiffLines.isEmpty());
    unpushedBanner.repaint();
    resized();
    repaint();
}

void FLintAudioProcessorEditor::refreshProjectStatus()
{
    auto binding = audioProcessor.getLocalBinding();
    if (! binding.has_value() || binding->flpPath.isEmpty())
    {
        if (projectStatus.has_value())
        {
            projectStatus.reset();
            updateBanners();
            resized();
        }
        return;
    }

    audioProcessor.getDaemonClient().getBinding (binding->bindingId,
                                                 [sp = safeThis, id = binding->bindingId] (DaemonClient::Result<ProjectStatus> res)
    {
        if (sp == nullptr || sp->audioProcessor.getBindingId() != id)
            return;
        if (res.ok)
        {
            sp->applyProjectStatus (res.value);
        }
        else if (res.statusCode == 404)
        {
            sp->projectStatus.reset();
            sp->updateBanners();
            sp->resized();
        }
    });
}

void FLintAudioProcessorEditor::refreshSessionState()
{
    // Many events ask for a refresh in a burst (a peer joining, a sync, path edits). Each refresh
    // re-fetches the whole session and rebuilds every timeline card, so coalesce them: the timer
    // runs the refresh once, shortly after the last request.
    if (! sessionRefreshPending)
    {
        sessionRefreshPending = true;
        sessionRefreshDueMs   = juce::Time::getMillisecondCounter() + 250;
    }
}

void FLintAudioProcessorEditor::refreshSessionStateNow()
{
    sessionRefreshPending = false;
    auto binding = audioProcessor.getLocalBinding();
    if (! binding.has_value())
        return;

    refreshProjectStatus();

    audioProcessor.getDaemonClient().getSessionState (binding->sessionId,
                                                      [sp = safeThis, sid = binding->sessionId] (DaemonClient::Result<SessionState> res)
    {
        if (sp == nullptr)
            return;
        // Drop a reply that arrives after Switch / rebinding to another session.
        auto current = sp->audioProcessor.getLocalBinding();
        if (! current.has_value() || current->sessionId != sid)
            return;
        if (! res.ok)
        {
            if (res.error.code == "session_not_found")
                sp->setToast ("Bound session not found on this daemon. Click Switch to rebind.", palette::warning);
            return;
        }
        sp->sessionState = std::move (res.value);
        sp->presenceStrip.setPeers (sp->sessionState->peers);
        sp->updateTimelineView();
        sp->updateCompatibilityView();
        sp->updateHeaderAndVisibility();
    });
}

void FLintAudioProcessorEditor::handleCreateSession()
{
    auto name = createNameEditor.getText().trim();
    auto flp  = createFlpEditor.getText().trim();
    if (name.isEmpty())
    {
        setToast ("Enter a session name first.", palette::warning);
        return;
    }

    setToast ("Creating session...", palette::accent);
    audioProcessor.getDaemonClient().createSession (name, [sp = safeThis, flp] (DaemonClient::Result<SessionCreated> res)
    {
        if (sp == nullptr) return;
        if (! res.ok)
        {
            sp->setToast ("Create failed: " + res.error.message, palette::danger);
            return;
        }
        juce::SystemClipboard::copyTextToClipboard (res.value.inviteTicket);
        sp->audioProcessor.bindSession (res.value.sessionId, flp);
        sp->setToast ("Session created & invite ticket copied to clipboard!", palette::online);
        sp->refreshAllFromDaemon();
    });
}

void FLintAudioProcessorEditor::handleJoinSession()
{
    auto ticket = joinTicketEditor.getText().trim();
    auto outDir = joinFolderEditor.getText().trim();
    if (ticket.isEmpty())
    {
        setToast ("Paste an invite ticket first.", palette::warning);
        return;
    }

    setToast ("Joining session and syncing metadata...", palette::accent);
    audioProcessor.getDaemonClient().joinSession (ticket, [sp = safeThis, outDir] (bool ok, juce::String sid, juce::String jid, ApiError err)
    {
        if (sp == nullptr) return;
        if (! ok)
        {
            sp->setToast ("Join failed: " + err.message, palette::danger);
            return;
        }
        sp->audioProcessor.bindSession (sid, {}, outDir);
        sp->setActiveJob (jid);
        sp->foreignBannerDismissed = false;
        sp->setToast ("Joining session... waiting for initial sync", palette::accent);
        sp->refreshAllFromDaemon();
    });
}

void FLintAudioProcessorEditor::handleBindExistingSession()
{
    int idx = existingSessionBox.getSelectedItemIndex();
    if (idx < 0 || idx >= (int) availableSessions.size())
    {
        setToast ("Pick an existing session from the dropdown.", palette::warning);
        return;
    }
    auto flp = existingFlpEditor.getText().trim();
    audioProcessor.bindSession (availableSessions[(size_t) idx].sessionId, flp);
    setToast ("Bound to session " + availableSessions[(size_t) idx].displayTitle(), palette::online);
    refreshSessionState();
}

void FLintAudioProcessorEditor::handlePush()
{
    auto binding = audioProcessor.getLocalBinding();
    if (! binding.has_value() || isJobBusy() || pushCheckPending)
        return;

    auto flpPath = flpPathEditor.getText().trim();
    if (flpPath.isEmpty() || ! juce::File (flpPath).existsAsFile())
    {
        pullAfterPushSnapshotId.clear();
        setToast ("Select an existing .flp or .zip project file before pushing.", palette::warning);
        return;
    }

    audioProcessor.updateBoundFlpPath (flpPath);
    if (! daemonSupportsWorkingCopy())
    {
        startPush();
        return;
    }

    // Warn when the file on disk has no FLint in it: whoever opens this version would have to
    // add FLint and link it by hand.
    pushCheckPending = true;
    audioProcessor.getDaemonClient().getBinding (binding->bindingId,
                                                 [sp = safeThis, id = binding->bindingId] (DaemonClient::Result<ProjectStatus> res)
    {
        if (sp == nullptr)
            return;
        sp->pushCheckPending = false;
        if (sp->audioProcessor.getBindingId() != id || sp->isJobBusy())
        {
            sp->pullAfterPushSnapshotId.clear();
            return;
        }
        if (res.ok)
            sp->applyProjectStatus (res.value);
        if (! res.ok || ! res.value.flintSaved.has_value() || *res.value.flintSaved)
        {
            sp->startPush();
            return;
        }
        askChoice (sp.getComponent(), "FLint is not saved in this project",
                   "The project file on disk has no FLint in it yet. Save the project in FL Studio first "
                   "(Ctrl+S, or Cmd+S on a Mac) so collaborators get FLint when they open this version.",
                   juce::MessageBoxIconType::WarningIcon, { "Push anyway", "Cancel" },
                   [sp] (int result)
                   {
                       if (sp == nullptr)
                           return;
                       if (result == 1)
                           sp->startPush();
                       else
                           sp->pullAfterPushSnapshotId.clear();
                   });
    });
}

void FLintAudioProcessorEditor::startPush()
{
    auto binding = audioProcessor.getLocalBinding();
    auto flpPath = flpPathEditor.getText().trim();
    if (! binding.has_value() || isJobBusy() || flpPath.isEmpty())
    {
        pullAfterPushSnapshotId.clear();
        return;
    }

    auto note = pushNoteEditor.getText().trim();

    juce::String previewPath;
    std::vector<float> previewPeaks;
    if (auto cap = audioProcessor.getCaptureEngine().getCompletedPreview(); cap.has_value() && cap->isValid())
    {
        previewPath  = cap->filePath;
        previewPeaks = cap->peaks;
    }

    setToast (previewPath.isNotEmpty() ? "Pushing snapshot with audio preview..." : "Pushing project snapshot...", palette::accent);
    beginJobRequest();
    audioProcessor.getDaemonClient().pushSession (binding->sessionId, flpPath, note, explicitParentId,
                                                  previewPath, previewPeaks,
                                                  [sp = safeThis] (DaemonClient::Result<juce::String> res)
    {
        if (sp == nullptr) return;
        if (! res.ok)
        {
            sp->jobRequestFailed();
            sp->setToast ("Push failed: " + res.error.message, palette::danger);
            return;
        }
        sp->pushNoteEditor.clear();
        sp->setActiveJob (res.value);
    });
}

void FLintAudioProcessorEditor::handlePull (const juce::String& snapshotId)
{
    auto binding = audioProcessor.getLocalBinding();
    if (! binding.has_value() || isJobBusy() || snapshotId.isEmpty())
        return; // one job at a time: a double click must not start a second pull

    if (! daemonSupportsWorkingCopy())
    {
        // An older background service can only download into a new folder.
        setToast ("Update FLint to pull into your project. Opening a copy instead.", palette::warning);
        startCopyPull (snapshotId);
        return;
    }

    if (binding->flpPath.isEmpty())
    {
        startWorkingCopyPull (snapshotId); // first checkout: nothing on disk to lose
        return;
    }

    // Ask for fresh unpushed changes: the banner can be a few seconds old.
    audioProcessor.getDaemonClient().getBinding (binding->bindingId,
                                                 [sp = safeThis, snapshotId, id = binding->bindingId] (DaemonClient::Result<ProjectStatus> res)
    {
        if (sp == nullptr || sp->audioProcessor.getBindingId() != id || sp->isJobBusy())
            return;
        if (res.ok)
            sp->applyProjectStatus (res.value);
        const bool unpushed = res.ok && res.value.unpushedKnown && ! res.value.unpushedChanges.isEmpty();
        if (! unpushed)
        {
            sp->startWorkingCopyPull (snapshotId);
            return;
        }

        const auto& changes = res.value.unpushedChanges;
        const auto shortId  = "#" + snapshotId.substring (0, 8);
        const bool writable = ! sp->sessionState.has_value() || sp->sessionState->session.writable;

        juce::String msg = "Your project has changes that are not in any version yet:\n";
        for (int i = 0; i < juce::jmin (4, changes.size()); ++i)
            msg << "  - " << changes[i] << "\n";
        if (changes.size() > 4)
            msg << "  (+" << (changes.size() - 4) << " more)\n";
        msg << "\n";
        if (writable)
            msg << "Push mine first: push your changes as a new version, then pull " << shortId << ".\n";
        msg << "Pull anyway: replace your project with " << shortId
            << ". Your current file is backed up and can be restored from Backups...";

        juce::StringArray buttons;
        if (writable)
            buttons.add ("Push mine first");
        buttons.add ("Pull anyway");
        buttons.add ("Cancel");

        askChoice (sp.getComponent(), "You have changes that are not pushed", msg,
                   juce::MessageBoxIconType::QuestionIcon, buttons,
                   [sp, snapshotId, writable] (int result)
                   {
                       if (sp == nullptr || result == 0 || sp->isJobBusy())
                           return;
                       if (writable && result == 1)
                       {
                           sp->pullAfterPushSnapshotId = snapshotId;
                           sp->handlePush();
                           return;
                       }
                       sp->startWorkingCopyPull (snapshotId);
                   });
    });
}

void FLintAudioProcessorEditor::handleOpenCopy (const juce::String& snapshotId)
{
    if (! audioProcessor.getLocalBinding().has_value() || isJobBusy() || snapshotId.isEmpty())
        return;
    startCopyPull (snapshotId);
}

void FLintAudioProcessorEditor::startWorkingCopyPull (const juce::String& snapshotId)
{
    auto binding = audioProcessor.getLocalBinding();
    if (! binding.has_value() || isJobBusy())
        return;

    // The daemon replaces the bound file when it knows this binding. Otherwise (first
    // checkout) it writes the project into this folder.
    const auto outDir = binding->flpPath.isNotEmpty()
                            ? juce::File (binding->flpPath).getParentDirectory().getFullPathName()
                            : defaultCheckoutDir();
    const auto shortId = "#" + snapshotId.substring (0, 8);
    setToast (binding->flpPath.isNotEmpty()
                  ? "Pulling " + shortId + " into your project (your current file is backed up first)..."
                  : "Downloading " + shortId + " into " + outDir + "...",
              palette::accent);
    beginJobRequest();
    pendingWorkingCopyPull = true;
    audioProcessor.getDaemonClient().pullSession (binding->sessionId, snapshotId, outDir, binding->bindingId, true,
                                                  [sp = safeThis] (DaemonClient::Result<juce::String> res)
    {
        if (sp == nullptr) return;
        if (! res.ok)
        {
            sp->jobRequestFailed();
            sp->setToast ("Pull failed: " + res.error.message, palette::danger);
            return;
        }
        sp->setActiveJob (res.value);
    });
}

void FLintAudioProcessorEditor::startCopyPull (const juce::String& snapshotId)
{
    auto binding = audioProcessor.getLocalBinding();
    if (! binding.has_value() || isJobBusy())
        return;

    setToast ("Downloading a copy of #" + snapshotId.substring (0, 8) + " into a new folder...", palette::accent);
    beginJobRequest();
    pendingWorkingCopyPull = false;
    audioProcessor.getDaemonClient().pullSession (binding->sessionId, snapshotId, binding->pullOutDir, {}, true,
                                                  [sp = safeThis] (DaemonClient::Result<juce::String> res)
    {
        if (sp == nullptr) return;
        if (! res.ok)
        {
            sp->jobRequestFailed();
            sp->setToast ("Pull failed: " + res.error.message, palette::danger);
            return;
        }
        sp->setActiveJob (res.value);
    });
}

void FLintAudioProcessorEditor::handleReloadNow()
{
    auto binding = audioProcessor.getLocalBinding();
    if (! binding.has_value() || binding->flpPath.isEmpty())
        return;
    juce::File flp (binding->flpPath);
    if (! flp.existsAsFile())
    {
        setToast ("The project file is missing: " + flp.getFullPathName(), palette::danger);
        return;
    }
    // FL Studio opens the file in its current window (asking first whether to save the open project).
    if (! openInFlStudio (flp))
        setToast ("Could not open the project. Open it from FL Studio's File menu.", palette::warning);
}

void FLintAudioProcessorEditor::handleDismissReload()
{
    auto binding = audioProcessor.getLocalBinding();
    if (! binding.has_value())
        return;
    audioProcessor.getDaemonClient().setReloadState (binding->bindingId, "dismiss",
                                                     [sp = safeThis, id = binding->bindingId] (DaemonClient::Result<ProjectStatus> res)
    {
        if (sp == nullptr || sp->audioProcessor.getBindingId() != id)
            return;
        if (! res.ok)
        {
            sp->setToast ("Could not dismiss: " + res.error.message, palette::danger);
            return;
        }
        sp->applyProjectStatus (res.value);
    });
}

void FLintAudioProcessorEditor::handleRestoreUndone (const FLintAudioProcessor::UndonePull& undone)
{
    auto binding = audioProcessor.getLocalBinding();
    if (! binding.has_value() || isJobBusy())
        return;

    if (undone.restoreBackupId.isNotEmpty())
    {
        audioProcessor.getDaemonClient().restoreBackup (binding->bindingId, undone.restoreBackupId,
                                                        [sp = safeThis, id = binding->bindingId] (DaemonClient::Result<ProjectStatus> res)
        {
            if (sp == nullptr)
                return;
            if (! res.ok)
            {
                sp->setToast ("Restore failed: " + res.error.message, palette::danger);
                return;
            }
            sp->audioProcessor.clearUndonePull();
            if (sp->audioProcessor.getBindingId() == id)
                sp->applyProjectStatus (res.value);
            sp->setToast ("Backup restored. Reload the project to see it.", palette::online);
        });
        return;
    }

    if (undone.snapshotId.isEmpty())
    {
        audioProcessor.clearUndonePull();
        return;
    }
    // Pull the same version again. What FL Studio saved is backed up first, as with any pull.
    startWorkingCopyPull (undone.snapshotId);
}

void FLintAudioProcessorEditor::handleKeepMine()
{
    auto binding = audioProcessor.getLocalBinding();
    if (! binding.has_value())
        return;
    audioProcessor.getDaemonClient().setReloadState (binding->bindingId, "keep_local",
                                                     [sp = safeThis, id = binding->bindingId] (DaemonClient::Result<ProjectStatus> res)
    {
        if (sp == nullptr)
            return;
        if (! res.ok)
        {
            sp->setToast ("Could not keep your file: " + res.error.message, palette::danger);
            if (res.statusCode >= 400 && res.statusCode < 500)
                sp->audioProcessor.clearUndonePull(); // nothing left to decide on the daemon side
            return;
        }
        sp->audioProcessor.clearUndonePull();
        if (sp->audioProcessor.getBindingId() == id)
            sp->applyProjectStatus (res.value);
        sp->setToast ("Kept the project you saved. Push it when you are ready.", palette::online);
    });
}

void FLintAudioProcessorEditor::handleBackupsMenu()
{
    auto binding = audioProcessor.getLocalBinding();
    if (! binding.has_value())
        return;

    audioProcessor.getDaemonClient().listBackups (binding->bindingId,
                                                  [sp = safeThis, id = binding->bindingId] (DaemonClient::Result<std::vector<BackupInfo>> res)
    {
        if (sp == nullptr || sp->audioProcessor.getBindingId() != id)
            return;
        if (! res.ok)
        {
            sp->setToast ("Could not list backups: " + res.error.message, palette::danger);
            return;
        }

        auto backups = std::make_shared<std::vector<BackupInfo>> (std::move (res.value));
        auto describe = [] (const BackupInfo& b)
        {
            const auto when = juce::Time (b.createdAtMs()).formatted ("%d %b %Y, %H:%M");
            const juce::String why = b.reason == "restore"
                                         ? juce::String ("before restoring a backup")
                                         : (b.replacedBy.isNotEmpty() ? "before pulling #" + b.replacedBy.substring (0, 8)
                                                                      : juce::String ("before a pull"));
            return when + "  (" + why + ")";
        };

        juce::PopupMenu menu;
        menu.addSectionHeader ("Restore an earlier project file");
        if (backups->empty())
            menu.addItem (1, "No backups yet. FLint makes one each time Pull or Restore replaces the file.", false, false);
        int itemId = 2;
        for (const auto& b : *backups)
            menu.addItem (itemId++, describe (b));

        menu.showMenuAsync (juce::PopupMenu::Options().withTargetComponent (&sp->backupsBtn),
                            [sp, backups, id, describe] (int chosen)
        {
            if (sp == nullptr || chosen < 2 || (size_t) (chosen - 2) >= backups->size())
                return;
            const auto backup = (*backups)[(size_t) (chosen - 2)];
            askChoice (sp.getComponent(), "Restore this backup?",
                       "Replace your project file with the backup from " + describe (backup) + "?\n"
                       "Your current file is backed up first, so you can undo this from Backups...",
                       juce::MessageBoxIconType::QuestionIcon, { "Restore", "Cancel" },
                       [sp, id, backupId = backup.backupId] (int result)
                       {
                           if (sp == nullptr || result != 1)
                               return;
                           sp->audioProcessor.getDaemonClient().restoreBackup (id, backupId,
                                                                               [sp, id] (DaemonClient::Result<ProjectStatus> r)
                           {
                               if (sp == nullptr)
                                   return;
                               if (! r.ok)
                               {
                                   sp->setToast ("Restore failed: " + r.error.message, palette::danger);
                                   return;
                               }
                               sp->audioProcessor.clearUndonePull();
                               if (sp->audioProcessor.getBindingId() == id)
                                   sp->applyProjectStatus (r.value);
                               sp->setToast ("Backup restored. Reload the project to see it.", palette::online);
                           });
                       });
        });
    });
}

void FLintAudioProcessorEditor::refreshLinkableBindings()
{
    audioProcessor.getDaemonClient().listBindings ([sp = safeThis] (DaemonClient::Result<std::vector<BindingInfo>> res)
    {
        if (sp == nullptr || ! res.ok)
            return;
        auto all = std::move (res.value);
        std::sort (all.begin(), all.end(), [] (const BindingInfo& a, const BindingInfo& b) { return a.updatedAt > b.updatedAt; });

        std::vector<BindingInfo> list;
        std::set<juce::String> seen;
        for (const auto& b : all)
        {
            if (b.flpPath.isEmpty() || ! juce::File (b.flpPath).existsAsFile())
                continue;
            if (! seen.insert (juce::File (b.flpPath).getFullPathName().toLowerCase() + "|" + b.sessionId).second)
                continue; // several FLint instances share this project
            list.push_back (b);
            if (list.size() >= 10)
                break;
        }
        sp->linkableBindings = std::move (list);
        sp->updateBanners();
        sp->resized();
        sp->repaint();
    });
}

void FLintAudioProcessorEditor::handleLinkMenu()
{
    if (linkableBindings.empty())
    {
        refreshLinkableBindings();
        return;
    }

    juce::PopupMenu menu;
    menu.addSectionHeader ("Link this FLint to a project");
    int itemId = 1;
    for (const auto& b : linkableBindings)
    {
        juce::String sessionName = b.sessionId.substring (0, 8);
        for (const auto& s : availableSessions)
        {
            if (s.sessionId == b.sessionId)
            {
                sessionName = s.displayTitle();
                break;
            }
        }
        menu.addItem (itemId++, juce::File (b.flpPath).getFileName() + "  (" + sessionName + ")");
    }

    auto choices = linkableBindings; // the list can change while the menu is open
    menu.showMenuAsync (juce::PopupMenu::Options().withMousePosition(), [sp = safeThis, choices] (int chosen)
    {
        if (sp == nullptr || chosen < 1 || chosen > (int) choices.size())
            return;
        const auto& b = choices[(size_t) (chosen - 1)];
        sp->audioProcessor.bindSession (b.sessionId, b.flpPath);
        // The user is in this project now, so a reload FLint asked for is done.
        sp->audioProcessor.getDaemonClient().setReloadState (sp->audioProcessor.getBindingId(), "dismiss",
                                                             [] (DaemonClient::Result<ProjectStatus>) {});
        sp->foreignBannerDismissed = false;
        sp->setToast ("Linked to " + juce::File (b.flpPath).getFileName() + ".", palette::online);
        sp->refreshAllFromDaemon();
    });
}

void FLintAudioProcessorEditor::applyProjectStatus (const ProjectStatus& status)
{
    projectStatus = status;
    if (status.unpushedKnown)
        showUnpushedChanges (status.unpushedChanges);
    updateBanners();
    resized();
    repaint();
}

bool FLintAudioProcessorEditor::daemonSupportsWorkingCopy() const
{
    return audioProcessor.getDaemonClient().getLastHealth().hasFeature ("working_copy_pull");
}

juce::String FLintAudioProcessorEditor::defaultCheckoutDir() const
{
    auto binding = audioProcessor.getLocalBinding();
    if (binding.has_value() && binding->pullOutDir.isNotEmpty())
        return binding->pullOutDir;
    juce::String name = sessionState.has_value() ? sessionState->session.displayTitle() : juce::String();
    if (name.trim().isEmpty() && binding.has_value())
        name = binding->sessionId.substring (0, 8);
    return juce::File::getSpecialLocation (juce::File::userDocumentsDirectory)
        .getChildFile ("FLint")
        .getChildFile (juce::File::createLegalFileName (name.trim()))
        .getFullPathName();
}

void FLintAudioProcessorEditor::updateBanners()
{
    for (auto* b : { &undoneBanner, &reloadBanner, &copyBanner, &newVersionBanner, &linkBanner })
        b->setVisible (false);

    const bool connected = (connState == DaemonClient::ConnectionState::Connected);
    const auto binding   = audioProcessor.getLocalBinding();

    if (! binding.has_value())
    {
        if (connected && ! linkBannerHidden && ! linkableBindings.empty() && ! showSettingsOverSetup)
            linkBanner.show ("Is this a project you already use with FLint, for example one FLint pulled? "
                             "Link this FLint to it to keep working in that session.",
                             palette::branchCyan,
                             "Choose project...", [this] { handleLinkMenu(); },
                             "Hide", [this]
                             {
                                 linkBannerHidden = true;
                                 updateBanners();
                                 resized();
                                 repaint();
                             });
        return;
    }

    const auto shortOf  = [] (const juce::String& id) { return "#" + id.substring (0, 8); };
    const auto fileName = juce::File (binding->flpPath).getFileName();

    if (const auto undone = audioProcessor.getUndonePull(); undone.has_value())
    {
        const bool wasRestore  = undone->restoreBackupId.isNotEmpty();
        const juce::String what = wasRestore ? juce::String ("the restored backup") : shortOf (undone->snapshotId);
        undoneBanner.show ("FL Studio saved the old project over " + what + ". Put " + what
                               + " back, or keep the project you just saved?",
                           palette::danger,
                           wasRestore ? juce::String ("Restore backup") : "Restore " + shortOf (undone->snapshotId),
                           [this, u = *undone] { handleRestoreUndone (u); },
                           "Keep mine", [this] { handleKeepMine(); });
    }
    else if (projectStatus.has_value() && projectStatus->reloadRequired.active)
    {
        const auto& pending      = projectStatus->reloadRequired;
        const bool restored      = pending.reason == "restore";
        const bool firstCheckout = pending.backupId.isEmpty() && ! restored;
        juce::String msg;
        if (firstCheckout)
            msg << "FLint downloaded " << shortOf (pending.snapshotId) << " as " << fileName
                << ". Open it in FL Studio to start working on it.";
        else if (restored)
            msg << "Your project file was restored from a backup. Reload it in FL Studio to see it.";
        else
            msg << "Your project file was updated to " << shortOf (pending.snapshotId)
                << ". Reload it in FL Studio to see the changes.";
        if (! firstCheckout)
            msg << " If FL Studio asks to save, choose No: your previous file is backed up.";
        if (projectStatus->flintSaved.has_value() && ! *projectStatus->flintSaved)
            msg << " This version has no FLint in it: after opening it, add FLint and use 'Choose project...' to link it.";
        reloadBanner.show (msg, palette::online,
                           firstCheckout ? "Open in FL Studio" : "Reload now", [this] { handleReloadNow(); },
                           "Dismiss", [this] { handleDismissReload(); });
    }

    if (const auto copy = audioProcessor.getDetectedCopy(); copy.isNotEmpty())
    {
        const juce::File copyFile (copy), boundFile (binding->flpPath);
        const auto copyName = copyFile.getFileName();
        juce::String msg, keepLabel = "Keep " + fileName;
        if (copyFile.getParentDirectory() == boundFile.getParentDirectory())
        {
            msg << "This project was saved as " << copyName << ". Use " << copyName
                << " from now on, so Push and Pull work with the new file?";
        }
        else
        {
            // Two copies of the project, often with the same name: one FLint pulled, one in
            // your own folder. Name the folders, and the file only when the names differ.
            const auto copyDir  = copyFile.getParentDirectory().getFileName();
            const auto boundDir = boundFile.getParentDirectory().getFileName();
            const auto sameName = copyName.equalsIgnoreCase (fileName);
            msg << "You saved " << copyName << " in '" << copyDir << "', but FLint is linked to "
                << (sameName ? juce::String ("the copy") : fileName) << " in '" << boundDir
                << "': Push uploads that file and your saves here do not show as changes."
                << " Use the file in '" << copyDir << "' from now on?";
            keepLabel = "Keep '" + boundDir + "'";
        }
        copyBanner.show (msg,
                         palette::branchCyan,
                         "Use this file", [this, copy]
                         {
                             audioProcessor.updateBoundFlpPath (copy);
                             flpPathEditor.setText (copy, false);
                             audioProcessor.clearDetectedCopy();
                             refreshSessionState();
                         },
                         keepLabel, [this] { audioProcessor.clearDetectedCopy(); });
    }

    // Newer versions are offered, never downloaded by themselves.
    if (! undoneBanner.isVisible() && ! reloadBanner.isVisible()
        && sessionState.has_value() && ! sessionState->snapshots.empty())
    {
        juce::String latestId, msg;
        if (binding->flpPath.isEmpty())
        {
            const auto& latest = sessionState->snapshots.back();
            const int n        = (int) sessionState->snapshots.size();
            latestId = latest.id;
            msg << "This session has " << n << (n == 1 ? " version" : " versions") << ". Pull the latest ("
                << shortOf (latest.id) << (latest.author.isNotEmpty() ? " from " + latest.author : juce::String())
                << ") into " << defaultCheckoutDir() << "?";
        }
        else if (projectStatus.has_value() && projectStatus->behindLatest && projectStatus->latestSnapshotId.isNotEmpty())
        {
            latestId = projectStatus->latestSnapshotId;
            msg << "New version " << shortOf (latestId)
                << (projectStatus->latestAuthor.isNotEmpty() ? " from " + projectStatus->latestAuthor : juce::String())
                << ". Pull it into your project?";
        }
        if (latestId.isNotEmpty() && latestId != hiddenNewVersionId)
            newVersionBanner.show (msg, palette::branchCyan,
                                   "Pull latest", [this, latestId] { handlePull (latestId); },
                                   "Not now", [this, latestId]
                                   {
                                       hiddenNewVersionId = latestId;
                                       updateBanners();
                                       resized();
                                       repaint();
                                   });
    }
}

void FLintAudioProcessorEditor::handleSync (bool all)
{
    auto binding = audioProcessor.getLocalBinding();
    if (! binding.has_value() || isJobBusy())
        return;

    setToast (all ? "Syncing all snapshot files..." : "Syncing latest snapshot files...", palette::accent);
    beginJobRequest();
    audioProcessor.getDaemonClient().syncSession (binding->sessionId, all,
                                                  [sp = safeThis] (DaemonClient::Result<juce::String> res)
    {
        if (sp == nullptr) return;
        if (! res.ok)
        {
            sp->jobRequestFailed();
            sp->setToast ("Sync failed: " + res.error.message, palette::danger);
            return;
        }
        sp->setActiveJob (res.value);
    });
}

void FLintAudioProcessorEditor::handlePrune (bool dryRun)
{
    auto binding = audioProcessor.getLocalBinding();
    if (! binding.has_value())
        return;

    int keep = juce::jmax (1, pruneKeepEditor.getText().getIntValue());
    audioProcessor.getDaemonClient().pruneSession (binding->sessionId, keep, dryRun,
                                                   [sp = safeThis] (DaemonClient::Result<PruneReport> res)
    {
        if (sp == nullptr) return;
        if (! res.ok)
        {
            sp->setToast ("Prune failed: " + res.error.message, palette::danger);
            return;
        }
        const auto& r = res.value;
        juce::String msg = (r.dryRun ? "[Dry run] " : "Pruned: ")
                           + juce::String (r.releasedBlobs) + " blob(s) eligible for GC, keeping "
                           + juce::String (r.keptSnapshots) + " newest snapshot(s)";
        sp->setToast (msg, palette::online);
    });
}

void FLintAudioProcessorEditor::handleShare (bool readOnly)
{
    auto binding = audioProcessor.getLocalBinding();
    if (! binding.has_value())
        return;

    const bool hideIp = hideIpToggle.getToggleState();
    audioProcessor.getDaemonClient().shareSession (binding->sessionId, readOnly, hideIp,
                                                   [sp = safeThis, readOnly] (DaemonClient::Result<juce::String> res)
    {
        if (sp == nullptr) return;
        if (! res.ok)
        {
            sp->setToast ("Share failed: " + res.error.message, palette::danger);
            return;
        }
        juce::SystemClipboard::copyTextToClipboard (res.value);
        sp->setToast (readOnly ? "Read-only seeder ticket copied to clipboard!"
                               : "Collaborator write ticket copied to clipboard!",
                      palette::online);
    });
}

void FLintAudioProcessorEditor::handleRotate()
{
    auto binding = audioProcessor.getLocalBinding();
    if (! binding.has_value())
        return;

    askChoice (this, "Rotate Session?",
        "This copies history to a brand-new session namespace and stops syncing the old one.\n"
        "Send the new invite ticket only to collaborators who should keep access.",
        juce::MessageBoxIconType::WarningIcon, { "Rotate Session", "Cancel" },
        [sp = safeThis, sid = binding->sessionId, flp = binding->flpPath, outDir = binding->pullOutDir] (int result)
        {
            if (sp == nullptr || result == 0)
                return;

            sp->setToast ("Rotating session...", palette::accent);
            sp->audioProcessor.getDaemonClient().rotateSession (sid, [sp, flp, outDir] (DaemonClient::Result<RotateResult> res)
            {
                if (sp == nullptr) return;
                if (! res.ok)
                {
                    sp->setToast ("Rotate failed: " + res.error.message, palette::danger);
                    return;
                }
                juce::SystemClipboard::copyTextToClipboard (res.value.created.inviteTicket);
                sp->audioProcessor.bindSession (res.value.created.sessionId, flp, outDir);
                sp->setToast ("Session rotated! New ticket copied to clipboard (" + juce::String (res.value.copiedEntries) + " entries copied).",
                              palette::online);
                sp->refreshAllFromDaemon();
            });
        });
}

void FLintAudioProcessorEditor::handleSaveProfile()
{
    auto name = displayNameEditor.getText().trim();
    if (name.isEmpty())
    {
        setToast ("Display name cannot be empty.", palette::warning);
        return;
    }

    audioProcessor.getDaemonClient().setProfile (name, [sp = safeThis] (DaemonClient::Result<ProfileInfo> res)
    {
        if (sp == nullptr) return;
        if (! res.ok)
        {
            sp->setToast ("Could not save display name: " + res.error.message, palette::danger);
            return;
        }
        sp->profile = res.value;
        sp->setToast ("Display name saved as \"" + res.value.displayName + "\"", palette::online);
        sp->refreshSessionState();
    });
}

void FLintAudioProcessorEditor::handleRecordPreviewToggle()
{
    auto& cap = audioProcessor.getCaptureEngine();
    auto st   = cap.getState();

    if (st == AudioCaptureEngine::State::Armed || st == AudioCaptureEngine::State::Recording)
    {
        cap.stop();
        updateCaptureUiState();
        return;
    }

    if (st == AudioCaptureEngine::State::Finalizing)
        return;

    // Stop audition playback before arming capture so we don't confuse playback with live input.
    audioProcessor.getAuditionPlayer().stop();

    int id = captureBarsBox.getSelectedId();
    int bars = (id == 100) ? 0 : juce::jmax (1, id);
    cap.arm (bars, true);
    updateCaptureUiState();
    resized();
}

void FLintAudioProcessorEditor::handleAuditionCapturedPreview (float seekNorm)
{
    auto cap = audioProcessor.getCaptureEngine().getCompletedPreview();
    if (! cap.has_value() || ! cap->isValid())
        return;

    auto& player = audioProcessor.getAuditionPlayer();
    auto cur = player.getStatus();
    if (cur.snapshotId == "__local_capture__" && cur.durationSecs > 0.0 && ! cur.loading)
    {
        player.seekNormalized (seekNorm);
        if (! cur.playing)
            player.togglePlayPause();
        return;
    }

    player.loadAndPlayFile ("__local_capture__", "Local Capture", cap->filePath, seekNorm);
}

void FLintAudioProcessorEditor::handleAuditionSnapshot (const SnapshotInfo& snap, float seekNorm, bool fromPlayButton)
{
    if (! snap.hasPreview || snap.previewAudioBlob.isEmpty())
        return;

    auto& player = audioProcessor.getAuditionPlayer();
    auto cur = player.getStatus();

    // If clicking the already-loaded snapshot, toggle Play/Pause or seek directly. (While it is
    // still loading, the clip in the player is the previous one: don't seek that.)
    if (cur.snapshotId == snap.id && cur.durationSecs > 0.0 && ! cur.loading)
    {
        if (fromPlayButton)
            player.togglePlayPause();
        else
        {
            player.seekNormalized (seekNorm);
            if (! cur.playing)
                player.togglePlayPause();
        }
        return;
    }

    // For seamless A/B switching: if another preview is actively playing and the user clicked Play,
    // keep the same relative playhead position!
    float startNorm = (seekNorm >= 0.0f) ? seekNorm : (cur.playing ? cur.normalizedPos : 0.0f);
    juce::String label = "#" + snap.id.substring (0, 8) + " (" + snap.author + ")";

    auto it = materializedBlobPaths.find (snap.previewAudioBlob);
    if (it != materializedBlobPaths.end() && juce::File (it->second).existsAsFile())
    {
        player.loadAndPlayFile (snap.id, label, it->second, startNorm);
        return;
    }

    auto binding = audioProcessor.getLocalBinding();
    if (! binding.has_value())
        return;

    // Show immediate loading indicator on the clicked snapshot
    timelineList.updateAuditionPlayback (snap.id, false, true, startNorm);
    setToast ("Fetching audio preview for #" + snap.id.substring (0, 8) + "...", palette::accent);

    juce::String fileName = "preview_" + snap.id.substring (0, 8) + ".flac";
    audioProcessor.getDaemonClient().getBlobPath (binding->sessionId, snap.previewAudioBlob, fileName,
                                                  [sp = safeThis, snapId = snap.id, blobHash = snap.previewAudioBlob, label, startNorm] (DaemonClient::Result<juce::String> res)
    {
        if (sp == nullptr) return;
        if (! res.ok)
        {
            sp->setToast ("Could not fetch preview: " + res.error.message, palette::danger);
            return;
        }
        sp->clearToast();
        sp->materializedBlobPaths[blobHash] = res.value;
        sp->audioProcessor.getAuditionPlayer().loadAndPlayFile (snapId, label, res.value, startNorm);
    });
}

void FLintAudioProcessorEditor::updateCaptureUiState()
{
    auto& cap = audioProcessor.getCaptureEngine();
    auto st   = cap.getState();

    const bool hasReady = (st == AudioCaptureEngine::State::Ready);
    if (hasReady)
    {
        if (auto p = cap.getCompletedPreview(); p.has_value())
            capturedWaveform.setPeaks (p->peaks);
    }

    capturedWaveform.setVisible (hasReady);
    discardPreviewBtn.setVisible (hasReady);
    captureStatusLabel.setVisible (st == AudioCaptureEngine::State::Armed
                                   || st == AudioCaptureEngine::State::Recording
                                   || st == AudioCaptureEngine::State::Finalizing);

    switch (st)
    {
        case AudioCaptureEngine::State::Idle:
            styleSecondaryButton (recPreviewBtn);
            recPreviewBtn.setButtonText ("Rec Preview");
            break;

        case AudioCaptureEngine::State::Armed:
            styleDangerButton (recPreviewBtn);
            recPreviewBtn.setButtonText ("Cancel Arm");
            captureStatusLabel.setColour (juce::Label::textColourId, palette::warning);
            captureStatusLabel.setText ("Armed: press Play in FL Studio (starts on the next bar)", juce::dontSendNotification);
            break;

        case AudioCaptureEngine::State::Recording:
            styleDangerButton (recPreviewBtn);
            recPreviewBtn.setButtonText ("Stop Rec");
            captureStatusLabel.setColour (juce::Label::textColourId, palette::danger.brighter (0.25f));
            captureStatusLabel.setText ("Recording preview: " + juce::String (cap.getRecordedSeconds(), 1) + "s"
                                            + (cap.didOverflow() ? " (buffer overflow)" : ""),
                                        juce::dontSendNotification);
            break;

        case AudioCaptureEngine::State::Finalizing:
            styleSecondaryButton (recPreviewBtn);
            recPreviewBtn.setButtonText ("Encoding...");
            captureStatusLabel.setColour (juce::Label::textColourId, palette::accent);
            captureStatusLabel.setText ("Encoding FLAC preview & waveform peaks...", juce::dontSendNotification);
            break;

        case AudioCaptureEngine::State::Ready:
            styleSecondaryButton (recPreviewBtn);
            recPreviewBtn.setButtonText ("Re-record");
            break;
    }
}

// =============================================================================
// UI Updates & Helpers
// =============================================================================

juce::String FLintAudioProcessorEditor::readWorkspaceBaseSnapshotId (const juce::String& flpPath,
                                                                     const juce::String& sessionId) const
{
    if (flpPath.isEmpty() || sessionId.isEmpty())
        return {};
    auto recFile = juce::File (flpPath).getParentDirectory().getChildFile (".flint").getChildFile (sessionId + ".json");
    if (! recFile.existsAsFile())
        return {};
    auto parsed = juce::JSON::parse (recFile);
    if (auto* obj = parsed.getDynamicObject())
        return obj->getProperty ("base_snapshot_id").toString();
    return {};
}

void FLintAudioProcessorEditor::updateHeaderAndVisibility()
{
    roleButton.setButtonText (audioProcessor.getPluginRole() == FLintAudioProcessor::PluginRole::Track ? "Track" : "Master");

    const bool connected = (connState == DaemonClient::ConnectionState::Connected);
    const auto binding   = audioProcessor.getLocalBinding();
    const bool isBound   = binding.has_value();

    retryConnButton.setVisible (! connected);
    copyTicketBtn.setVisible (isBound && connected);
    unlinkBtn.setVisible (isBound);
    presenceStrip.setVisible (isBound);

    // Settings can be opened from the Setup screen too (beta.1 #2). The one settings view moves
    // between the Settings tab and the editor itself, over the setup cards.
    if (isBound)
        showSettingsOverSetup = false;
    const bool settingsOverSetup = ! isBound && showSettingsOverSetup;
    setupSettingsBtn.setVisible (! isBound);
    setupSettingsBtn.setButtonText (settingsOverSetup ? "Back" : "Settings");
    if (settingsOverSetup)
    {
        if (settingsViewport.getParentComponent() != this)
            addAndMakeVisible (settingsViewport);
    }
    else if (settingsViewport.getParentComponent() != &settingsTab)
    {
        settingsTab.addAndMakeVisible (settingsViewport);
    }
    settingsViewport.setVisible (isBound || settingsOverSetup);

    // Without a session only the profile, This Computer and About cards make sense.
    settingsContent.bound = isBound;
    for (auto* c : std::initializer_list<juce::Component*> {
             &syncLatestBtn, &syncAllBtn, &pruneKeepEditor, &pruneDryBtn, &pruneNowBtn,
             &hideIpToggle, &shareWriteBtn, &shareReadBtn, &rotateBtn })
        c->setVisible (isBound);

    tabs.setVisible (isBound);
    setupViewport.setVisible (! isBound && ! settingsOverSetup);

    if (isBound)
    {
        if (! flpPathEditor.hasKeyboardFocus (true))
            flpPathEditor.setText (binding->flpPath, false);
        bool writable = ! sessionState.has_value() || sessionState->session.writable;
        rotateBtn.setEnabled (connected && writable);
    }
    updateJobUiState();
    backupsBtn.setVisible (isBound && binding->flpPath.isNotEmpty() && daemonSupportsWorkingCopy());

    createSubmitBtn.setEnabled (connected);
    joinSubmitBtn.setEnabled (connected);
    existingBindBtn.setEnabled (connected);

    const bool showForeign = ! isBound && audioProcessor.isForeignBinding() && ! foreignBannerDismissed;
    foreignJoinBtn.setVisible (showForeign);
    foreignDismissBtn.setVisible (showForeign);

    auto health = audioProcessor.getDaemonClient().getLastHealth();
    settingsContent.daemonVersionText = health.daemonVersion.isNotEmpty() ? ("v" + health.daemonVersion) : juce::String();
    settingsContent.repaint();

    updateBanners();
    resized();
    repaint();
}

void FLintAudioProcessorEditor::updateTimelineView()
{
    auto binding = audioProcessor.getLocalBinding();
    if (! sessionState.has_value() || ! binding.has_value())
    {
        timelineList.setData ({}, {}, {}, true);
        clearBaseBtn.setVisible (false);
        return;
    }

    auto baseId = readWorkspaceBaseSnapshotId (binding->flpPath, binding->sessionId);
    timelineList.setData (sessionState->snapshots, baseId, explicitParentId, sessionState->session.writable);
    clearBaseBtn.setVisible (explicitParentId.isNotEmpty());
    if (explicitParentId.isNotEmpty())
        clearBaseBtn.setButtonText ("Base: #" + explicitParentId.substring (0, 6) + " x");
}

void FLintAudioProcessorEditor::updateCompatibilityView()
{
    if (! sessionState.has_value())
    {
        tabs.setTabName (1, "Compatibility");
        compatContent.setReports ({}, false, 0);
        return;
    }

    int warnCount = sessionState->totalCompatibilityWarnings();
    tabs.setTabName (1, warnCount > 0 ? ("Compatibility (" + juce::String (warnCount) + ")") : "Compatibility");
    compatContent.setReports (sessionState->compatibility,
                              ! sessionState->snapshots.empty(),
                              (int) sessionState->peers.size());
}

void FLintAudioProcessorEditor::setToast (const juce::String& message, juce::Colour accent, bool showPullButtons)
{
    toastMessage        = message;
    toastColour         = accent;
    toastVisible        = true;
    toastHasPullActions = showPullButtons;

    openInFlBtn.setVisible (toastVisible && toastHasPullActions && lastPulledFlpPath.isNotEmpty());
    showInFolderBtn.setVisible (toastVisible && toastHasPullActions && (lastPulledFlpPath.isNotEmpty() || lastPulledDir.isNotEmpty()));
    dismissToastBtn.setVisible (toastVisible);

    resized();
    repaint();
}

void FLintAudioProcessorEditor::clearToast()
{
    toastVisible        = false;
    toastHasPullActions = false;
    openInFlBtn.setVisible (false);
    showInFolderBtn.setVisible (false);
    dismissToastBtn.setVisible (false);
    resized();
    repaint();
}

// =============================================================================
// Painting & Layout
// =============================================================================

void FLintAudioProcessorEditor::paint (juce::Graphics& g)
{
    g.fillAll (palette::bgDark);

    const auto binding = audioProcessor.getLocalBinding();
    const bool isBound = binding.has_value();

    // Top Header Bar
    auto headerArea = getLocalBounds().removeFromTop (isBound ? 94 : 48);
    g.setColour (palette::bgSurface);
    g.fillRect (headerArea);
    g.setColour (palette::border);
    g.fillRect (0, headerArea.getBottom() - 1, getWidth(), 1);

    // Row 1: Brand + Transport + Connection Status
    auto row1 = headerArea.removeFromTop (44).reduced (12, 8);
    g.setFont (juce::Font (juce::FontOptions (17.0f, juce::Font::bold)));
    g.setColour (palette::accent);
    g.drawText ("FLint", row1.removeFromLeft (52), juce::Justification::centredLeft, false);

    // Space for roleButton (already placed at x=66..124)
    row1.removeFromLeft (68);

    // Live DAW transport pill
    auto tr = audioProcessor.getTransportSnapshot();
    if (tr.hasValidPosition)
    {
        juce::String trText = juce::String (tr.bpm, 1) + " BPM" + text::spacedBullet + "Bar "
                              + juce::String (tr.bar) + "." + juce::String ((int) tr.beat);
        g.setFont (juce::Font (juce::FontOptions (11.5f)));
        g.setColour (tr.isPlaying ? palette::online : palette::textMuted);
        g.drawText (trText, row1.removeFromLeft (155), juce::Justification::centredLeft, true);
    }

    // Connection status indicator on the right (leaving space for retry button if visible)
    int rightReserve = (retryConnButton.isVisible() ? 66 : 0) + (setupSettingsBtn.isVisible() ? 76 : 0);
    auto statusArea = row1.withTrimmedRight (rightReserve);
    juce::Colour dotCol = palette::textMuted;
    juce::String statusLabel = connDetail;
    switch (connState)
    {
        case DaemonClient::ConnectionState::Connected:
            dotCol      = downloadStatus.isNotEmpty() ? palette::accent : palette::online;
            statusLabel = downloadStatus.isNotEmpty() ? downloadStatus : juce::String ("Connected");
            break;
        case DaemonClient::ConnectionState::Connecting:      dotCol = palette::accent;  statusLabel = "Connecting..."; break;
        case DaemonClient::ConnectionState::StartingDaemon:  dotCol = palette::accent;  statusLabel = "Starting daemon..."; break;
        case DaemonClient::ConnectionState::VersionMismatch: dotCol = palette::danger;  statusLabel = "Update FLint"; break;
        case DaemonClient::ConnectionState::Disconnected:    dotCol = palette::warning; statusLabel = "Reconnecting..."; break;
    }

    g.setFont (juce::Font (juce::FontOptions (11.5f, juce::Font::bold)));
    int statusW = (int) std::ceil (juce::GlyphArrangement::getStringWidth (g.getCurrentFont(), statusLabel)) + 16;
    auto badgeRect = statusArea.removeFromRight (statusW);
    g.setColour (dotCol);
    g.fillEllipse ((float) badgeRect.getX(), (float) badgeRect.getCentreY() - 3.5f, 7.0f, 7.0f);
    g.setColour (palette::textSecondary);
    g.drawText (statusLabel, badgeRect.withTrimmedLeft (11), juce::Justification::centredLeft, false);

    // Row 2 (when bound): Session Name
    if (isBound)
    {
        auto row2 = headerArea.removeFromTop (24).reduced (12, 0);
        juce::String title = sessionState.has_value()
                                 ? sessionState->session.displayTitle()
                                 : binding->sessionId.substring (0, 12);
        if (sessionState.has_value() && ! sessionState->session.writable)
            title << "  [Read-Only]";

        g.setFont (juce::Font (juce::FontOptions (14.0f, juce::Font::bold)));
        g.setColour (palette::textPrimary);
        g.drawText (title, row2.withTrimmedRight (170), juce::Justification::centredLeft, true);
    }

    // Contextual Banners below header
    int y = isBound ? 98 : 52;

    if (connState == DaemonClient::ConnectionState::VersionMismatch)
    {
        juce::Rectangle<int> banner (10, y, getWidth() - 20, 34);
        g.setColour (palette::danger.withAlpha (0.20f));
        g.fillRoundedRectangle (banner.toFloat(), 6.0f);
        g.setColour (palette::danger);
        g.drawRoundedRectangle (banner.toFloat().reduced (0.5f), 6.0f, 1.0f);
        g.setFont (juce::Font (juce::FontOptions (12.0f, juce::Font::bold)));
        g.drawText (connDetail, banner.reduced (10, 0), juce::Justification::centredLeft, true);
        y += 40;
    }

    const bool showForeign = ! isBound && audioProcessor.isForeignBinding() && ! foreignBannerDismissed;
    if (showForeign)
    {
        juce::Rectangle<int> banner (10, y, getWidth() - 20, 56);
        g.setColour (palette::branchCyan.withAlpha (0.14f));
        g.fillRoundedRectangle (banner.toFloat(), 8.0f);
        g.setColour (palette::branchCyan.withAlpha (0.65f));
        g.drawRoundedRectangle (banner.toFloat().reduced (0.5f), 8.0f, 1.0f);
        g.setFont (juce::Font (juce::FontOptions (12.0f, juce::Font::bold)));
        g.setColour (palette::textPrimary);
        g.drawText ("This project was linked to a FLint session on another computer. Join it?",
                    banner.reduced (10, 6).removeFromTop (20), juce::Justification::centredLeft, true);
        y += 62;
    }

    if (toastVisible)
    {
        int toastH = toastHasPullActions ? 62 : 36;
        juce::Rectangle<int> banner (10, toastTop, getWidth() - 20, toastH);
        g.setColour (toastColour.withAlpha (0.15f));
        g.fillRoundedRectangle (banner.toFloat(), 6.0f);
        g.setColour (toastColour.withAlpha (0.65f));
        g.drawRoundedRectangle (banner.toFloat().reduced (0.5f), 6.0f, 1.0f);
        g.setFont (juce::Font (juce::FontOptions (12.0f)));
        g.setColour (palette::textPrimary);
        auto textArea = banner.reduced (10, 6).withTrimmedRight (28);
        if (toastHasPullActions)
            textArea = textArea.removeFromTop (22);
        g.drawFittedText (toastMessage, textArea, juce::Justification::centredLeft, 2);
    }

    // Paint section labels inside Setup & Settings cards via child repainting if needed
    if (! isBound && setupViewport.isVisible())
    {
        // Setup cards are painted directly inside setupContent? Let's draw a subtle hint if disconnected.
    }
}

void FLintAudioProcessorEditor::resized()
{
    const auto binding = audioProcessor.getLocalBinding();
    const bool isBound = binding.has_value();

    // Header Row 1 buttons
    roleButton.setBounds (66, 11, 58, 22);
    if (retryConnButton.isVisible())
        retryConnButton.setBounds (getWidth() - 68, 11, 56, 22);
    if (setupSettingsBtn.isVisible())
        setupSettingsBtn.setBounds (getWidth() - 12 - 70 - (retryConnButton.isVisible() ? 62 : 0), 11, 70, 22);

    // Header Row 2 & 3 (when bound)
    if (isBound)
    {
        unlinkBtn.setBounds (getWidth() - 72, 46, 60, 22);
        copyTicketBtn.setBounds (getWidth() - 166, 46, 88, 22);
        presenceStrip.setBounds (12, 70, getWidth() - 24, 22);
    }

    int y = isBound ? 98 : 52;

    if (connState == DaemonClient::ConnectionState::VersionMismatch)
        y += 40;

    const bool showForeign = ! isBound && audioProcessor.isForeignBinding() && ! foreignBannerDismissed;
    if (showForeign)
    {
        foreignJoinBtn.setBounds (20, y + 28, 102, 22);
        foreignDismissBtn.setBounds (128, y + 28, 96, 22);
        y += 62;
    }

    for (auto* b : { &undoneBanner, &reloadBanner, &copyBanner, &newVersionBanner, &linkBanner })
    {
        if (! b->isVisible())
            continue;
        const int h = b->heightForWidth (getWidth() - 20);
        b->setBounds (10, y, getWidth() - 20, h);
        y += h + 6;
    }

    toastTop = y;
    if (toastVisible)
    {
        int toastH = toastHasPullActions ? 62 : 36;
        dismissToastBtn.setBounds (getWidth() - 36, y + 6, 22, 22);
        if (toastHasPullActions)
        {
            openInFlBtn.setBounds (20, y + 32, 134, 24);
            showInFolderBtn.setBounds (162, y + 32, 114, 24);
        }
        y += toastH + 6;
    }

    auto mainArea = getLocalBounds().withTop (y);

    // -------------------------------------------------------------------------
    // Unbound: Session Setup View
    // -------------------------------------------------------------------------
    if (! isBound && showSettingsOverSetup)
    {
        settingsViewport.setBounds (mainArea);
        layoutSettings (settingsViewport.getLocalBounds(), false);
        return;
    }

    if (! isBound)
    {
        setupViewport.setBounds (mainArea);
        int cw = juce::jmax (380, mainArea.getWidth() - 14);
        const int pad = 22;
        const int innerW = cw - pad * 2;

        // Card 1: Create Session (topY = 10, height = 156)
        createNameEditor.setBounds (pad, 60, innerW, 28);
        createFlpEditor.setBounds (pad, 94, innerW - 86, 28);
        createBrowseBtn.setBounds (pad + innerW - 80, 94, 80, 28);
        createSubmitBtn.setBounds (pad, 128, 180, 28);

        // Card 2: Join Session (topY = 178, height = 156)
        joinTicketEditor.setBounds (pad, 228, innerW, 28);
        joinFolderEditor.setBounds (pad, 262, innerW - 86, 28);
        joinBrowseBtn.setBounds (pad + innerW - 80, 262, 80, 28);
        joinSubmitBtn.setBounds (pad, 296, 150, 28);

        // Card 3: Bind Existing Session (topY = 346, height = 156)
        existingSessionBox.setBounds (pad, 396, innerW, 28);
        existingFlpEditor.setBounds (pad, 430, innerW - 86, 28);
        existingBrowseBtn.setBounds (pad + innerW - 80, 430, 80, 28);
        existingBindBtn.setBounds (pad, 464, 150, 28);

        setupContent.setSize (cw, juce::jmax (mainArea.getHeight(), 520));
        return;
    }

    // -------------------------------------------------------------------------
    // Bound: Tabbed Workspace
    // -------------------------------------------------------------------------
    tabs.setBounds (mainArea);
    auto tabBounds = timelineTab.getLocalBounds();

    // Tab 1: Timeline
    {
        auto area = tabBounds.reduced (10, 8);
        auto flpRow = area.removeFromTop (28);
        flpBrowseBtn.setBounds (flpRow.removeFromRight (82));
        flpRow.removeFromRight (6);
        if (backupsBtn.isVisible())
        {
            backupsBtn.setBounds (flpRow.removeFromRight (82));
            flpRow.removeFromRight (6);
        }
        flpPathEditor.setBounds (flpRow);

        area.removeFromTop (6);

        if (unpushedBanner.isVisible() && ! unpushedBanner.lines.isEmpty())
        {
            int bh = 32 + juce::jmin (3, unpushedBanner.lines.size()) * 16;
            unpushedBanner.setBounds (area.removeFromTop (bh));
            area.removeFromTop (6);
        }

        // Push row
        auto pushRow = area.removeFromTop (30);
        pushBtn.setBounds (pushRow.removeFromRight (74));
        pushRow.removeFromRight (6);
        if (clearBaseBtn.isVisible())
        {
            clearBaseBtn.setBounds (pushRow.removeFromRight (116));
            pushRow.removeFromRight (6);
        }
        pushNoteEditor.setBounds (pushRow);

        area.removeFromTop (6);

        // Phase 5: Bar-synced preview capture row
        auto recRow = area.removeFromTop (28);
        captureBarsBox.setBounds (recRow.removeFromLeft (86));
        recRow.removeFromLeft (6);
        recPreviewBtn.setBounds (recRow.removeFromLeft (98));
        recRow.removeFromLeft (6);

        if (capturedWaveform.isVisible())
        {
            discardPreviewBtn.setBounds (recRow.removeFromRight (24));
            recRow.removeFromRight (4);
            capturedWaveform.setBounds (recRow);
        }
        else if (captureStatusLabel.isVisible())
        {
            captureStatusLabel.setBounds (recRow);
        }

        // Audition A/B bar, under the capture row: at the bottom it was cut off whenever FL
        // Studio showed less of the window than its full height (testing log #12).
        if (auditionBar.isVisible())
        {
            area.removeFromTop (6);
            auto barArea = area.removeFromTop (34);
            auditionBar.setBounds (barArea);

            auto inner = auditionBar.getLocalBounds().reduced (4, 3);
            auditionStopBtn.setBounds (inner.removeFromRight (48));
            inner.removeFromRight (4);
            auditionPlayPauseBtn.setBounds (inner.removeFromRight (56));
            inner.removeFromRight (6);
            loudnessMatchToggle.setBounds (inner.removeFromRight (114));
            inner.removeFromRight (6);
            auditionLabel.setBounds (inner);
        }

        area.removeFromTop (6);
        timelineViewport.setBounds (area);
        timelineList.updateHeightForWidth (juce::jmax (360, area.getWidth() - 12));
    }

    // Tab 2: Compatibility
    {
        compatViewport.setBounds (compatTab.getLocalBounds());
        compatContent.updateHeightForWidth (juce::jmax (360, compatTab.getWidth() - 12));
    }

    // Tab 3: Settings & About
    settingsViewport.setBounds (settingsTab.getLocalBounds());
    layoutSettings (settingsViewport.getLocalBounds(), true);
}

void FLintAudioProcessorEditor::layoutSettings (juce::Rectangle<int> viewBounds, bool bound)
{
    const int cw = juce::jmax (360, viewBounds.getWidth() - 14);
    const int pad = 22;
    const int innerW = cw - pad * 2;
    const auto L = SettingsCardBackdrop::layoutFor (bound);

    // Profile
    displayNameEditor.setBounds (pad, L.profile + 34, innerW - 106, 28);
    saveNameBtn.setBounds (pad + innerW - 100, L.profile + 34, 100, 28);

    // Sync & Disk (session only)
    if (L.sync >= 0)
    {
        syncLatestBtn.setBounds (pad, L.sync + 34, 120, 28);
        syncAllBtn.setBounds (pad + 128, L.sync + 34, 100, 28);
        pruneKeepEditor.setBounds (pad, L.sync + 72, 64, 28);
        pruneDryBtn.setBounds (pad + 72, L.sync + 72, 86, 28);
        pruneNowBtn.setBounds (pad + 166, L.sync + 72, 130, 28);
    }

    // Sharing & Access (session only)
    if (L.sharing >= 0)
    {
        hideIpToggle.setBounds (pad, L.sharing + 32, innerW, 24);
        shareWriteBtn.setBounds (pad, L.sharing + 62, 146, 28);
        shareReadBtn.setBounds (pad + 154, L.sharing + 62, 210, 28);
        rotateBtn.setBounds (pad, L.sharing + 98, 146, 28);
    }

    // About FLint
    sourceLinkBtn.setBounds (pad, L.about + 96, 180, 28);

    // This Computer
    autoStartToggle.setBounds (pad, L.thisComputer + 32, innerW, 24);
    autoPruneEditor.setBounds (pad, L.thisComputer + 64, 64, 28);
    autoPruneApplyBtn.setBounds (pad + innerW - 70, L.thisComputer + 64, 70, 28);
    openLogsBtn.setBounds (pad, L.thisComputer + 96, 150, 28);

    settingsContent.setSize (cw, juce::jmax (viewBounds.getHeight(), L.total));
    settingsContent.repaint();
}
