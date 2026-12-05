// SPDX-License-Identifier: AGPL-3.0-or-later
// FLint plugin. Copyright (C) 2026 The FLint authors.
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU Affero General Public License as published by the Free Software Foundation, either
// version 3 of the License, or (at your option) any later version. It is distributed WITHOUT
// ANY WARRANTY; see plugin/LICENSE for the full licence.

#pragma once

#include <JuceHeader.h>
#include "FLintLookAndFeel.h"
#include <functional>
#include <memory>
#include <vector>

namespace flint
{

/** A question drawn inside FLint's own window, in FLint's colours (testing log #3): a juce
    AlertWindow is a separate desktop window, outside FL Studio's plugin window and in the
    default look.

    It covers its parent, dims it, and shows a card with a title, the message and buttons. The
    callback gets 1 for the first button, 2 for the second, ..., and 0 for the last one (the
    cancel button), for Escape, or when the parent goes away. It deletes itself. */
class ChoiceOverlay : public juce::Component,
                      private juce::ComponentListener
{
public:
    /** Show the question over `parent`. The first button is drawn as the main action. */
    static void show (juce::Component& parent, const juce::String& title, const juce::String& message,
                      juce::Colour accent, const juce::StringArray& buttons,
                      std::function<void (int)> onResult)
    {
        auto* overlay = new ChoiceOverlay (parent, title, message, accent, buttons, std::move (onResult));
        parent.addAndMakeVisible (overlay);
        overlay->setBounds (parent.getLocalBounds());
        overlay->toFront (true);
        overlay->grabKeyboardFocus();
    }

    ~ChoiceOverlay() override
    {
        if (parent != nullptr)
            parent->removeComponentListener (this);
    }

    void paint (juce::Graphics& g) override
    {
        g.fillAll (juce::Colours::black.withAlpha (0.55f));
        const auto card = cardBounds();
        g.setColour (palette::bgSurface);
        g.fillRoundedRectangle (card.toFloat(), 10.0f);
        g.setColour (accent.withAlpha (0.75f));
        g.drawRoundedRectangle (card.toFloat().reduced (0.5f), 10.0f, 1.2f);

        auto inner = card.reduced (padding);
        g.setColour (accent);
        g.setFont (titleFont());
        g.drawFittedText (title, inner.removeFromTop (titleHeight), juce::Justification::centredLeft, 2);
        inner.removeFromTop (gap);
        messageLayout (inner.getWidth()).draw (g, inner.removeFromTop (messageHeight (inner.getWidth())).toFloat());
    }

    void resized() override
    {
        const auto card = cardBounds();
        auto row = card.reduced (padding).removeFromBottom (buttonHeight);
        // Right to left: the cancel button ends the row, the main action sits next to it.
        for (int i = (int) buttons.size(); --i >= 0;)
        {
            auto& b = *buttons[(size_t) i];
            const int w = juce::jmax (84, b.getBestWidthForHeight (buttonHeight) + 24);
            b.setBounds (row.removeFromRight (w));
            row.removeFromRight (8);
        }
    }

    bool keyPressed (const juce::KeyPress& key) override
    {
        if (key == juce::KeyPress::escapeKey)
        {
            finish (0);
            return true;
        }
        if (key == juce::KeyPress::returnKey && ! buttons.empty())
        {
            finish (buttons.size() > 1 ? 1 : 0);
            return true;
        }
        return true; // modal: keys do not reach the editor behind
    }

    // Clicks on the dimmed area do nothing (they never reach the editor behind either).
    void mouseDown (const juce::MouseEvent&) override {}

private:
    ChoiceOverlay (juce::Component& p, const juce::String& t, const juce::String& m, juce::Colour a,
                   const juce::StringArray& labels, std::function<void (int)> cb)
        : parent (&p), title (t), message (m), accent (a), onResult (std::move (cb))
    {
        setWantsKeyboardFocus (true);
        setInterceptsMouseClicks (true, true);
        for (int i = 0; i < labels.size(); ++i)
        {
            auto b = std::make_unique<juce::TextButton> (labels[i]);
            const bool last = (i == labels.size() - 1);
            const int code  = last ? 0 : i + 1;
            if (i == 0 && labels.size() > 1)
                stylePrimaryButton (*b);
            else
                styleSecondaryButton (*b);
            b->onClick = [this, code] { finish (code); };
            addAndMakeVisible (*b);
            buttons.push_back (std::move (b));
        }
        p.addComponentListener (this);
    }

    static constexpr int padding = 18, gap = 10, titleHeight = 22, buttonHeight = 30;

    static juce::Font titleFont() { return juce::Font (juce::FontOptions (15.5f, juce::Font::bold)); }

    juce::TextLayout messageLayout (int width) const
    {
        juce::AttributedString text;
        text.append (message, juce::Font (juce::FontOptions (13.0f)), palette::textPrimary);
        text.setLineSpacing (2.0f);
        juce::TextLayout layout;
        layout.createLayout (text, (float) juce::jmax (1, width));
        return layout;
    }

    int messageHeight (int width) const
    {
        return (int) std::ceil (messageLayout (width).getHeight());
    }

    juce::Rectangle<int> cardBounds() const
    {
        const int w     = juce::jmin (460, getWidth() - 32);
        const int textW = w - 2 * padding;
        const int h     = juce::jmin (getHeight() - 32,
                                      2 * padding + titleHeight + gap + messageHeight (textW) + 16 + buttonHeight);
        return getLocalBounds().withSizeKeepingCentre (juce::jmax (200, w), juce::jmax (120, h));
    }

    void finish (int code)
    {
        if (finished)
            return;
        finished = true;
        setVisible (false);
        auto cb = std::move (onResult);
        // Delete after this click has been handled (the button that was clicked is ours).
        juce::Component::SafePointer<ChoiceOverlay> self (this);
        juce::MessageManager::callAsync ([self] { delete self.getComponent(); });
        if (cb)
            cb (code);
    }

    void componentMovedOrResized (juce::Component& c, bool, bool wasResized) override
    {
        if (wasResized && &c == parent)
            setBounds (parent->getLocalBounds());
    }

    void componentBeingDeleted (juce::Component& c) override
    {
        if (&c != parent)
            return;
        // The editor is closing: answer "cancel" and go now, not later (the plugin may be
        // unloaded before a queued deletion would run).
        c.removeComponentListener (this);
        parent = nullptr;
        auto cb = std::move (onResult);
        finished = true;
        if (cb)
            cb (0);
        delete this;
    }

    juce::Component* parent;
    juce::String title, message;
    juce::Colour accent;
    std::function<void (int)> onResult;
    std::vector<std::unique_ptr<juce::TextButton>> buttons;
    bool finished = false;

    JUCE_DECLARE_NON_COPYABLE_WITH_LEAK_DETECTOR (ChoiceOverlay)
};

} // namespace flint
