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
 * Draws the branch-aware snapshot timeline using `parent_ids` so parallel branches are
 * clearly visible alongside version cards with diff tags, missing-sample warnings, and
 * Pull / Continue / Set-as-Base actions.
 */
class TimelineListComponent : public juce::Component
{
public:
    struct Callbacks
    {
        std::function<void (const SnapshotInfo&)> onPull;
        std::function<void (const SnapshotInfo&)> onContinueFrom;
        std::function<void (const SnapshotInfo&)> onSelectBase;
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
            addAndMakeVisible (card);
            rowComponents.add (card);
        }

        updateHeightForWidth (juce::jmax (380, getWidth()));
        resized();
        repaint();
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

        // Draw branch graph rail on the left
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

        // Map snapshot ID -> center Y
        std::map<juce::String, std::pair<float, float>> nodePos;
        for (const auto& r : rows)
            nodePos[r.snapshot.id] = { laneX (r.lane), (float) r.cardY + 20.0f };

        // Draw edges from each node down to its parent(s)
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

        // Draw nodes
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
        int diffLines = juce::jmin (4, r.snapshot.diffSummary.size());
        if (diffLines > 0)
            h += diffLines * 16 + 6;
        if (! r.snapshot.missingSamples.isEmpty())
            h += 22;
        return juce::jmax (96, h);
    }

    class SnapshotCard : public juce::Component
    {
    public:
        SnapshotCard (const RowData& rowData, bool writable, const Callbacks& cbs)
            : data (rowData), callbacks (cbs)
        {
            styleSecondaryButton (pullBtn);
            styleSecondaryButton (continueBtn);
            styleSecondaryButton (baseBtn);

            pullBtn.setTooltip ("Download this version into a new folder");
            continueBtn.setTooltip ("Pull this version and set it as your active project folder");
            baseBtn.setTooltip ("Use this version as the explicit parent for your next Push");

            pullBtn.onClick = [this]()
            {
                if (callbacks.onPull)
                    callbacks.onPull (data.snapshot);
            };
            continueBtn.onClick = [this]()
            {
                if (callbacks.onContinueFrom)
                    callbacks.onContinueFrom (data.snapshot);
            };
            baseBtn.onClick = [this]()
            {
                if (callbacks.onSelectBase)
                    callbacks.onSelectBase (data.snapshot);
            };

            addAndMakeVisible (pullBtn);
            addAndMakeVisible (continueBtn);
            if (writable)
                addAndMakeVisible (baseBtn);
        }

        void resized() override
        {
            auto bottom = getLocalBounds().reduced (10, 8).removeFromBottom (24);
            pullBtn.setBounds (bottom.removeFromLeft (58));
            bottom.removeFromLeft (6);
            continueBtn.setBounds (bottom.removeFromLeft (118));
            if (baseBtn.isVisible())
            {
                bottom.removeFromLeft (6);
                baseBtn.setBounds (bottom.removeFromLeft (88));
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

            // Author + timestamp
            auto authorText = data.snapshot.author.isNotEmpty() ? data.snapshot.author : "Producer";
            auto timeText   = formatUnixTime (data.snapshot.createdAt);
            auto shortId    = "#" + data.snapshot.id.substring (0, 8);

            g.setFont (juce::Font (juce::FontOptions (13.0f, juce::Font::bold)));
            g.setColour (palette::textPrimary);
            int authorW = juce::jmin (140, (int) std::ceil (juce::GlyphArrangement::getStringWidth (g.getCurrentFont(), authorText)) + 8);
            g.drawText (authorText, topRow.removeFromLeft (authorW), juce::Justification::centredLeft, true);

            // Badges on the right of topRow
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

            // Short ID + BPM + time in remaining top space
            juce::String metaLine = shortId;
            if (data.snapshot.bpm > 0.0)
                metaLine << "  •  " << juce::String (data.snapshot.bpm, 1) << " BPM";
            if (timeText.isNotEmpty())
                metaLine << "  •  " << timeText;

            g.setFont (juce::Font (juce::FontOptions (11.5f)));
            g.setColour (palette::textMuted);
            g.drawText (metaLine, topRow, juce::Justification::centredLeft, true);

            // Note line
            if (data.snapshot.note.isNotEmpty())
            {
                auto noteRow = area.removeFromTop (20);
                g.setFont (juce::Font (juce::FontOptions (12.5f)));
                g.setColour (palette::textPrimary.withAlpha (0.92f));
                g.drawText (data.snapshot.note, noteRow, juce::Justification::centredLeft, true);
            }

            // Diff summary lines (up to 4)
            if (! data.snapshot.diffSummary.isEmpty())
            {
                area.removeFromTop (3);
                g.setFont (juce::Font (juce::FontOptions (11.5f)));
                g.setColour (palette::textSecondary);
                int maxLines = juce::jmin (4, data.snapshot.diffSummary.size());
                for (int i = 0; i < maxLines; ++i)
                {
                    auto lineRow = area.removeFromTop (16);
                    juce::String line = "• " + data.snapshot.diffSummary[i];
                    if (i == 3 && data.snapshot.diffSummary.size() > 4)
                        line << "  (+" << (data.snapshot.diffSummary.size() - 4) << " more)";
                    g.drawText (line, lineRow, juce::Justification::centredLeft, true);
                }
            }

            // Missing samples warning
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
        }

    private:
        RowData data;
        Callbacks callbacks;
        juce::TextButton pullBtn     { "Pull" };
        juce::TextButton continueBtn { "Continue from here" };
        juce::TextButton baseBtn     { "Set as Base" };
    };

    Callbacks callbacks;
    std::vector<RowData> rows;
    juce::OwnedArray<SnapshotCard> rowComponents;
    juce::String activeBaseId;
    juce::String selectedParentId;
    bool canWrite = true;
};

} // namespace flint
