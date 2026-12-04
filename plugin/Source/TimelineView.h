// SPDX-License-Identifier: AGPL-3.0-or-later
// FLint plugin. Copyright (C) 2026 The FLint authors.
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU Affero General Public License as published by the Free Software Foundation, either
// version 3 of the License, or (at your option) any later version. It is distributed WITHOUT
// ANY WARRANTY; see plugin/LICENSE for the full licence.

#pragma once

#include "DaemonTypes.h"
#include "FLintLookAndFeel.h"
#include <functional>
#include <map>
#include <set>
#include <vector>

namespace flint
{

/**
 * Clickable mirror-bar waveform strip for version preview auditioning.
 */
class WaveformStrip : public juce::Component
{
public:
    std::function<void (float /*normalizedPos*/)> onSeekOrPlay;

    void setPeaks (const std::vector<float>& p)
    {
        peaks = p;
        repaint();
    }

    void setPlaybackState (bool isActive, bool isPlaying, float normPos)
    {
        if (active == isActive && playing == isPlaying && std::abs (playhead - normPos) < 0.002f)
            return;
        active   = isActive;
        playing  = isPlaying;
        playhead = juce::jlimit (0.0f, 1.0f, normPos);
        repaint();
    }

    void mouseDown (const juce::MouseEvent& e) override
    {
        handlePointer (e);
    }

    void mouseDrag (const juce::MouseEvent& e) override
    {
        handlePointer (e);
    }

    void paint (juce::Graphics& g) override
    {
        auto bounds = getLocalBounds().toFloat();
        g.setColour (palette::bgInput);
        g.fillRoundedRectangle (bounds, 5.0f);
        g.setColour (active ? palette::accent.withAlpha (0.65f) : palette::border);
        g.drawRoundedRectangle (bounds.reduced (0.5f), 5.0f, 1.0f);

        auto inner = bounds.reduced (6.0f, 4.0f);
        const int numBars = peaks.empty() ? 48 : (int) peaks.size();
        const float slotW = inner.getWidth() / (float) juce::jmax (1, numBars);
        const float barW  = juce::jmax (1.5f, slotW - 1.2f);
        const float midY  = inner.getCentreY();
        const float maxH  = inner.getHeight() * 0.48f;

        for (int i = 0; i < numBars; ++i)
        {
            const float normX = ((float) i + 0.5f) / (float) numBars;
            const float amp   = peaks.empty() ? 0.14f : juce::jlimit (0.08f, 1.0f, peaks[(size_t) i]);
            const float halfH = juce::jmax (1.5f, amp * maxH);
            const float x     = inner.getX() + (float) i * slotW;

            const bool played = active && (normX <= playhead);
            g.setColour (played ? palette::accent : (active ? palette::accent.withAlpha (0.40f) : palette::textMuted.withAlpha (0.65f)));
            g.fillRoundedRectangle (x, midY - halfH, barW, halfH * 2.0f, 1.0f);
        }

        if (active)
        {
            const float px = inner.getX() + playhead * inner.getWidth();
            g.setColour (palette::textPrimary);
            g.fillRect (px - 0.75f, inner.getY(), 1.5f, inner.getHeight());
        }
    }

private:
    void handlePointer (const juce::MouseEvent& e)
    {
        if (! onSeekOrPlay || getWidth() <= 12)
            return;
        const float norm = juce::jlimit (0.0f, 0.99f, (float) (e.x - 6) / (float) (getWidth() - 12));
        onSeekOrPlay (norm);
    }

    std::vector<float> peaks;
    bool active = false;
    bool playing = false;
    float playhead = 0.0f;
};

/**
 * Draws the branch-aware snapshot timeline using `parent_ids` so parallel branches are
 * clearly visible alongside version cards with clickable waveform previews, diff tags,
 * missing-sample warnings, and Pull / Continue / Set-as-Base actions.
 */
class TimelineListComponent : public juce::Component
{
public:
    struct Callbacks
    {
        std::function<void (const SnapshotInfo&)> onPull;
        std::function<void (const SnapshotInfo&)> onOpenCopy;
        std::function<void (const SnapshotInfo&)> onSelectBase;
        std::function<void (const SnapshotInfo&, float /*seekNorm*/, bool /*fromPlayButton*/)> onAudition;
    };

    explicit TimelineListComponent (Callbacks cbs) : callbacks (std::move (cbs)) {}

    void setData (const std::vector<SnapshotInfo>& chronologicalSnapshots,
                  const juce::String& workspaceBaseId,
                  const juce::String& explicitParentId,
                  bool writable)
    {
        rows.clear();
        rowComponents.clear();
        activeBaseId     = workspaceBaseId;
        selectedParentId = explicitParentId;
        canWrite         = writable;

        // Compute branch tips (snapshots not referenced as a parent by any other snapshot)
        std::set<juce::String> hasChildren;
        for (const auto& s : chronologicalSnapshots)
            for (const auto& pid : s.parentIds)
                hasChildren.insert (pid);

        // Assign lanes (0 = main trunk, 1..3 = parallel branches) walking oldest -> newest
        std::map<juce::String, int> laneOf;
        std::set<juce::String> claimedFirstChild;
        int nextBranchLane = 1;

        for (const auto& s : chronologicalSnapshots)
        {
            int lane = 0;
            if (! s.parentIds.isEmpty())
            {
                auto primaryParent = s.parentIds[0];
                auto it = laneOf.find (primaryParent);
                int parentLane = (it != laneOf.end()) ? it->second : 0;

                if (claimedFirstChild.insert (primaryParent).second)
                {
                    lane = parentLane;
                }
                else
                {
                    lane = juce::jmin (3, nextBranchLane++);
                    if (nextBranchLane > 3)
                        nextBranchLane = 1;
                }
            }
            laneOf[s.id] = lane;
        }

        // Display newest first
        const juce::String latestId = chronologicalSnapshots.empty() ? juce::String() : chronologicalSnapshots.back().id;
        for (int i = (int) chronologicalSnapshots.size() - 1; i >= 0; --i)
        {
            const auto& s = chronologicalSnapshots[(size_t) i];
            RowData r;
            r.snapshot   = s;
            r.lane       = laneOf[s.id];
            r.isLatest   = (s.id == latestId);
            r.isTip      = (hasChildren.find (s.id) == hasChildren.end());
            r.isBranch   = (r.lane > 0) || (r.isTip && ! r.isLatest);
            r.isBase     = (activeBaseId.isNotEmpty() && s.id == activeBaseId);
            r.isSelected = (selectedParentId.isNotEmpty() && s.id == selectedParentId);
            r.isMerge    = (s.parentIds.size() > 1);
            if (! s.parentIds.isEmpty())
            {
                auto it = laneOf.find (s.parentIds[0]);
                r.parentLane = (it != laneOf.end()) ? it->second : r.lane;
            }
            else
            {
                r.parentLane = r.lane;
            }
            rows.push_back (std::move (r));
        }

        for (size_t i = 0; i < rows.size(); ++i)
        {
            auto* card = new SnapshotCard (rows[i], canWrite, callbacks);
            card->setActionsEnabled (actionsEnabled);
            addAndMakeVisible (card);
            rowComponents.add (card);
        }

        updateAuditionPlayback (auditionSnapshotId, auditionPlaying, auditionLoading, auditionNormPos);
        updateHeightForWidth (juce::jmax (380, getWidth()));
        resized();
        repaint();
    }

    /** Disable Pull / Open a copy on every card while a job runs (or the daemon is away),
        so a double click can't start a second pull. */
    void setActionsEnabled (bool enabled)
    {
        actionsEnabled = enabled;
        for (auto* card : rowComponents)
            card->setActionsEnabled (enabled);
    }

    void updateAuditionPlayback (const juce::String& activeSnapshotId, bool playing, bool loading, float normPos)
    {
        auditionSnapshotId = activeSnapshotId;
        auditionPlaying    = playing;
        auditionLoading    = loading;
        auditionNormPos    = normPos;

        for (auto* card : rowComponents)
            card->updateAuditionState (activeSnapshotId, playing, loading, normPos);
    }

    void updateHeightForWidth (int width)
    {
        if (rows.empty())
        {
            setSize (width, 140);
            return;
        }

        int y = 8;
        const int cardW = juce::jmax (240, width - kRailWidth - 12);
        for (size_t i = 0; i < rows.size(); ++i)
        {
            int h = estimateCardHeight (rows[i], cardW);
            rows[i].cardY = y;
            rows[i].cardH = h;
            y += h + kRowGap;
        }
        setSize (width, juce::jmax (140, y + 8));
    }

    void resized() override
    {
        const int cardW = juce::jmax (240, getWidth() - kRailWidth - 12);
        for (int i = 0; i < rowComponents.size(); ++i)
        {
            const auto& r = rows[(size_t) i];
            rowComponents[i]->setBounds (kRailWidth, r.cardY, cardW, r.cardH);
        }
    }

    void paint (juce::Graphics& g) override
    {
        g.fillAll (palette::bgDark);

        if (rows.empty())
        {
            g.setColour (palette::textMuted);
            g.setFont (juce::Font (juce::FontOptions (13.5f)));
            g.drawFittedText ("No versions pushed yet.\nSave your project in FL Studio and click Push to create v1.",
                              getLocalBounds().reduced (24),
                              juce::Justification::centred,
                              3);
            return;
        }

        auto laneX = [] (int lane) -> float { return 14.0f + (float) lane * 11.0f; };
        auto laneColour = [] (int lane) -> juce::Colour
        {
            switch (lane)
            {
                case 0:  return palette::accent;
                case 1:  return palette::branchCyan;
                case 2:  return palette::mergePurple;
                default: return palette::online;
            }
        };

        std::map<juce::String, std::pair<float, float>> nodePos;
        for (const auto& r : rows)
            nodePos[r.snapshot.id] = { laneX (r.lane), (float) r.cardY + 20.0f };

        for (const auto& r : rows)
        {
            auto from = nodePos[r.snapshot.id];
            auto col  = laneColour (r.lane).withAlpha (0.75f);

            for (const auto& pid : r.snapshot.parentIds)
            {
                auto it = nodePos.find (pid);
                if (it == nodePos.end())
                    continue;

                auto to = it->second;
                juce::Path p;
                p.startNewSubPath (from.first, from.second);
                if (std::abs (from.first - to.first) < 0.5f)
                {
                    p.lineTo (to.first, to.second);
                }
                else
                {
                    float midY = (from.second + to.second) * 0.5f;
                    p.cubicTo (from.first, midY, to.first, midY, to.first, to.second);
                }
                g.setColour (col);
                g.strokePath (p, juce::PathStrokeType (2.0f));
            }
        }

        for (const auto& r : rows)
        {
            auto pos = nodePos[r.snapshot.id];
            auto col = r.isBase ? palette::online : laneColour (r.lane);
            g.setColour (palette::bgDark);
            g.fillEllipse (pos.first - 6.0f, pos.second - 6.0f, 12.0f, 12.0f);
            g.setColour (col);
            g.fillEllipse (pos.first - 4.5f, pos.second - 4.5f, 9.0f, 9.0f);
            if (r.isLatest || r.isBase)
            {
                g.setColour (col.withAlpha (0.35f));
                g.drawEllipse (pos.first - 7.0f, pos.second - 7.0f, 14.0f, 14.0f, 1.5f);
            }
        }
    }

private:
    static constexpr int kRailWidth = 54;
    static constexpr int kRowGap    = 8;

    struct RowData
    {
        SnapshotInfo snapshot;
        int lane = 0;
        int parentLane = 0;
        bool isLatest = false;
        bool isTip = false;
        bool isBranch = false;
        bool isBase = false;
        bool isSelected = false;
        bool isMerge = false;
        int cardY = 0;
        int cardH = 112;
    };

    static int estimateCardHeight (const RowData& r, int /*cardW*/)
    {
        int h = 68; // header + buttons row
        if (r.snapshot.note.isNotEmpty())
            h += 20;
        if (r.snapshot.hasPreview)
            h += 38;
        int diffLines = juce::jmin (4, r.snapshot.diffSummary.size());
        if (diffLines > 0)
            h += diffLines * 16 + 6;
        if (! r.snapshot.missingSamples.isEmpty())
            h += 22;
        if (r.snapshot.flintSaved.has_value() && ! *r.snapshot.flintSaved)
            h += 20;
        return juce::jmax (96, h);
    }

    class SnapshotCard : public juce::Component
    {
    public:
        SnapshotCard (const RowData& rowData, bool writable, const Callbacks& cbs)
            : data (rowData), callbacks (cbs)
        {
            styleSecondaryButton (pullBtn);
            styleLinkButton (openCopyBtn);
            styleSecondaryButton (baseBtn);
            stylePrimaryButton (playBtn);

            pullBtn.setTooltip ("Update your project file to this version. Your current file is backed up first.");
            openCopyBtn.setTooltip ("Download this version into a separate new folder. Your project is not changed.");
            baseBtn.setTooltip ("Use this version as the explicit parent for your next Push");
            playBtn.setTooltip ("Audition this version's loudness-matched audio preview");

            pullBtn.onClick = [this]()
            {
                if (callbacks.onPull)
                    callbacks.onPull (data.snapshot);
            };
            openCopyBtn.onClick = [this]()
            {
                if (callbacks.onOpenCopy)
                    callbacks.onOpenCopy (data.snapshot);
            };
            baseBtn.onClick = [this]()
            {
                if (callbacks.onSelectBase)
                    callbacks.onSelectBase (data.snapshot);
            };
            playBtn.onClick = [this]()
            {
                if (callbacks.onAudition)
                    callbacks.onAudition (data.snapshot, -1.0f, true);
            };

            waveform.setPeaks (data.snapshot.previewPeaks);
            waveform.onSeekOrPlay = [this] (float normPos)
            {
                if (callbacks.onAudition)
                    callbacks.onAudition (data.snapshot, normPos, false);
            };

            addAndMakeVisible (pullBtn);
            addAndMakeVisible (openCopyBtn);
            if (writable)
                addAndMakeVisible (baseBtn);

            if (data.snapshot.hasPreview)
            {
                addAndMakeVisible (playBtn);
                addAndMakeVisible (waveform);
            }
        }

        void setActionsEnabled (bool enabled)
        {
            pullBtn.setEnabled (enabled);
            openCopyBtn.setEnabled (enabled);
        }

        void updateAuditionState (const juce::String& activeSnapshotId, bool playing, bool loading, float normPos)
        {
            if (! data.snapshot.hasPreview)
                return;

            const bool isMine = (activeSnapshotId == data.snapshot.id);
            waveform.setPlaybackState (isMine, isMine && playing, isMine ? normPos : 0.0f);

            if (isMine && loading)
                playBtn.setButtonText ("...");
            else if (isMine && playing)
                playBtn.setButtonText ("Pause");
            else
                playBtn.setButtonText ("Play");
        }

        void resized() override
        {
            auto inner = getLocalBounds().reduced (10, 8);
            auto bottom = inner.removeFromBottom (24);

            pullBtn.setBounds (bottom.removeFromLeft (56));
            if (baseBtn.isVisible())
            {
                bottom.removeFromLeft (6);
                baseBtn.setBounds (bottom.removeFromLeft (86));
            }
            openCopyBtn.setBounds (bottom.removeFromRight (juce::jmin (bottom.getWidth(), 92)));

            if (data.snapshot.hasPreview)
            {
                inner.removeFromBottom (6);
                auto waveRow = inner.removeFromBottom (30);
                playBtn.setBounds (waveRow.removeFromLeft (54));
                waveRow.removeFromLeft (6);
                waveform.setBounds (waveRow);
            }
        }

        void paint (juce::Graphics& g) override
        {
            auto bounds = getLocalBounds().toFloat().reduced (0.5f);
            g.setColour (data.isSelected ? palette::bgElevated.brighter (0.04f) : palette::bgSurface);
            g.fillRoundedRectangle (bounds, 8.0f);

            auto borderCol = data.isSelected
                                 ? palette::accent
                                 : (data.isBase ? palette::online.withAlpha (0.6f) : palette::border);
            g.setColour (borderCol);
            g.drawRoundedRectangle (bounds, 8.0f, 1.0f);

            auto area = getLocalBounds().reduced (10, 8);
            auto topRow = area.removeFromTop (20);

            auto authorText = data.snapshot.author.isNotEmpty() ? data.snapshot.author : "Producer";
            auto timeText   = formatUnixTime (data.snapshot.createdAt);
            auto shortId    = "#" + data.snapshot.id.substring (0, 8);

            g.setFont (juce::Font (juce::FontOptions (13.0f, juce::Font::bold)));
            g.setColour (palette::textPrimary);
            int authorW = juce::jmin (140, (int) std::ceil (juce::GlyphArrangement::getStringWidth (g.getCurrentFont(), authorText)) + 8);
            g.drawText (authorText, topRow.removeFromLeft (authorW), juce::Justification::centredLeft, true);

            auto drawPill = [&] (const juce::String& label, juce::Colour bg, juce::Colour fg)
            {
                g.setFont (juce::Font (juce::FontOptions (10.0f, juce::Font::bold)));
                int w = (int) std::ceil (juce::GlyphArrangement::getStringWidth (g.getCurrentFont(), label)) + 12;
                auto pill = topRow.removeFromRight (w).reduced (0, 2);
                topRow.removeFromRight (4);
                g.setColour (bg);
                g.fillRoundedRectangle (pill.toFloat(), 4.0f);
                g.setColour (fg);
                g.drawText (label, pill, juce::Justification::centred, false);
            };

            if (data.isSelected)
                drawPill ("NEXT BASE", palette::accent, palette::bgDark);
            if (data.isBase)
                drawPill ("BASE", palette::online.withAlpha (0.22f), palette::online);
            if (data.isLatest)
                drawPill ("LATEST", palette::accent.withAlpha (0.22f), palette::accent);
            if (data.isMerge)
                drawPill ("MERGE", palette::mergePurple.withAlpha (0.22f), palette::mergePurple);
            else if (data.isBranch)
                drawPill ("BRANCH", palette::branchCyan.withAlpha (0.22f), palette::branchCyan);

            juce::String metaLine = shortId;
            if (data.snapshot.bpm > 0.0)
                metaLine << text::spacedBullet << juce::String (data.snapshot.bpm, 1) << " BPM";
            if (timeText.isNotEmpty())
                metaLine << text::spacedBullet << timeText;

            g.setFont (juce::Font (juce::FontOptions (11.5f)));
            g.setColour (palette::textMuted);
            g.drawText (metaLine, topRow, juce::Justification::centredLeft, true);

            if (data.snapshot.note.isNotEmpty())
            {
                auto noteRow = area.removeFromTop (20);
                g.setFont (juce::Font (juce::FontOptions (12.5f)));
                g.setColour (palette::textPrimary.withAlpha (0.92f));
                g.drawText (data.snapshot.note, noteRow, juce::Justification::centredLeft, true);
            }

            if (! data.snapshot.diffSummary.isEmpty())
            {
                area.removeFromTop (3);
                g.setFont (juce::Font (juce::FontOptions (11.5f)));
                g.setColour (palette::textSecondary);
                int maxLines = juce::jmin (4, data.snapshot.diffSummary.size());
                for (int i = 0; i < maxLines; ++i)
                {
                    auto lineRow = area.removeFromTop (16);
                    juce::String line = text::bullet + " " + data.snapshot.diffSummary[i];
                    if (i == 3 && data.snapshot.diffSummary.size() > 4)
                        line << "  (+" << (data.snapshot.diffSummary.size() - 4) << " more)";
                    g.drawText (line, lineRow, juce::Justification::centredLeft, true);
                }
            }

            if (! data.snapshot.missingSamples.isEmpty())
            {
                area.removeFromTop (2);
                auto warnRow = area.removeFromTop (18);
                g.setFont (juce::Font (juce::FontOptions (11.5f, juce::Font::bold)));
                g.setColour (palette::warning);
                juce::String msg = "Warning: " + juce::String (data.snapshot.missingSamples.size())
                                   + " sample(s) missing on pusher's disk";
                g.drawText (msg, warnRow, juce::Justification::centredLeft, true);
            }

            if (data.snapshot.flintSaved.has_value() && ! *data.snapshot.flintSaved)
            {
                area.removeFromTop (2);
                auto row = area.removeFromTop (18);
                g.setFont (juce::Font (juce::FontOptions (11.5f)));
                g.setColour (palette::warning.withAlpha (0.85f));
                g.drawText ("Saved without FLint: add FLint again after opening this version",
                            row, juce::Justification::centredLeft, true);
            }
        }

    private:
        RowData data;
        Callbacks callbacks;
        juce::TextButton pullBtn     { "Pull" };
        juce::TextButton openCopyBtn { "Open a copy" };
        juce::TextButton baseBtn     { "Set as Base" };
        juce::TextButton playBtn     { "Play" };
        WaveformStrip waveform;
    };

    Callbacks callbacks;
    std::vector<RowData> rows;
    juce::OwnedArray<SnapshotCard> rowComponents;
    juce::String activeBaseId;
    juce::String selectedParentId;
    bool canWrite = true;
    bool actionsEnabled = true;

    juce::String auditionSnapshotId;
    bool auditionPlaying = false;
    bool auditionLoading = false;
    float auditionNormPos = 0.0f;
};

} // namespace flint
