// SPDX-License-Identifier: AGPL-3.0-or-later
// FLint plugin. Copyright (C) 2026 The FLint authors.
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU Affero General Public License as published by the Free Software Foundation, either
// version 3 of the License, or (at your option) any later version. It is distributed WITHOUT
// ANY WARRANTY; see plugin/LICENSE for the full licence.

#pragma once

#include <JuceHeader.h>

namespace flint
{

namespace palette
{
    inline const juce::Colour bgDark      { 0xff13151a };
    inline const juce::Colour bgSurface   { 0xff1b1f27 };
    inline const juce::Colour bgElevated  { 0xff232833 };
    inline const juce::Colour bgInput     { 0xff161920 };
    inline const juce::Colour border      { 0xff2e3442 };
    inline const juce::Colour borderFocus { 0xffff8a2b };

    inline const juce::Colour accent      { 0xffff8a2b }; // Warm FLint ember orange
    inline const juce::Colour accentHover { 0xffff9f4d };
    inline const juce::Colour online      { 0xff22c55e };
    inline const juce::Colour warning     { 0xfff59e0b };
    inline const juce::Colour danger      { 0xffef4444 };
    inline const juce::Colour branchCyan  { 0xff38bdf8 };
    inline const juce::Colour mergePurple { 0xffa78bfa };

    inline const juce::Colour textPrimary   { 0xfff1f5f9 };
    inline const juce::Colour textSecondary { 0xff94a3b8 };
    inline const juce::Colour textMuted     { 0xff64748b };
}

/** Non-ASCII UI glyphs. Keep every other string literal plain ASCII: juce::String's
    `const char*` constructor reads bytes as ASCII, so a raw UTF-8 literal turns into
    mojibake (beta.1 bug #3). CI rejects non-ASCII characters in plugin string literals. */
namespace text
{
    inline const juce::String bullet       { juce::CharPointer_UTF8 ("\xe2\x80\xa2") };       // "*"
    inline const juce::String spacedBullet { juce::CharPointer_UTF8 ("  \xe2\x80\xa2  ") };   // "  *  "
    inline const juce::String dot          { juce::CharPointer_UTF8 (" \xc2\xb7 ") };         // " . "
}

class FLintLookAndFeel : public juce::LookAndFeel_V4
{
public:
    FLintLookAndFeel()
    {
        setColour (juce::ResizableWindow::backgroundColourId, palette::bgDark);
        setColour (juce::Label::textColourId, palette::textPrimary);
        setColour (juce::TextEditor::backgroundColourId, palette::bgInput);
        setColour (juce::TextEditor::textColourId, palette::textPrimary);
        setColour (juce::TextEditor::outlineColourId, palette::border);
        setColour (juce::TextEditor::focusedOutlineColourId, palette::borderFocus);
        setColour (juce::TextEditor::highlightColourId, palette::accent.withAlpha (0.28f));
        setColour (juce::CaretComponent::caretColourId, palette::accent);

        setColour (juce::ComboBox::backgroundColourId, palette::bgInput);
        setColour (juce::ComboBox::textColourId, palette::textPrimary);
        setColour (juce::ComboBox::outlineColourId, palette::border);
        setColour (juce::ComboBox::arrowColourId, palette::textSecondary);
        setColour (juce::PopupMenu::backgroundColourId, palette::bgElevated);
        setColour (juce::PopupMenu::textColourId, palette::textPrimary);
        setColour (juce::PopupMenu::highlightedBackgroundColourId, palette::accent.withAlpha (0.25f));
        setColour (juce::PopupMenu::highlightedTextColourId, palette::textPrimary);

        setColour (juce::TextButton::buttonColourId, palette::bgElevated);
        setColour (juce::TextButton::buttonOnColourId, palette::accent);
        setColour (juce::TextButton::textColourOffId, palette::textPrimary);
        setColour (juce::TextButton::textColourOnId, palette::bgDark);

        setColour (juce::ToggleButton::textColourId, palette::textSecondary);
        setColour (juce::ToggleButton::tickColourId, palette::accent);
        setColour (juce::ToggleButton::tickDisabledColourId, palette::border);

        setColour (juce::TabbedComponent::backgroundColourId, palette::bgDark);
        setColour (juce::TabbedComponent::outlineColourId, palette::border);
        setColour (juce::TabbedButtonBar::tabOutlineColourId, juce::Colours::transparentBlack);
        setColour (juce::TabbedButtonBar::frontOutlineColourId, juce::Colours::transparentBlack);
        setColour (juce::TabbedButtonBar::tabTextColourId, palette::textSecondary);
        setColour (juce::TabbedButtonBar::frontTextColourId, palette::textPrimary);

        setColour (juce::ScrollBar::thumbColourId, palette::border.brighter (0.25f));
        setColour (juce::ScrollBar::trackColourId, juce::Colours::transparentBlack);
    }

    void drawButtonBackground (juce::Graphics& g,
                               juce::Button& button,
                               const juce::Colour& backgroundColour,
                               bool shouldDrawButtonAsHighlighted,
                               bool shouldDrawButtonAsDown) override
    {
        if (button.getProperties()["flintLink"])
        {
            // Link style: no box, only a faint highlight under the mouse.
            if (button.isEnabled() && (shouldDrawButtonAsHighlighted || shouldDrawButtonAsDown))
            {
                g.setColour (palette::bgElevated.withAlpha (shouldDrawButtonAsDown ? 0.9f : 0.6f));
                g.fillRoundedRectangle (button.getLocalBounds().toFloat().reduced (0.5f), 6.0f);
            }
            return;
        }

        auto bounds = button.getLocalBounds().toFloat().reduced (0.5f);
        auto base = backgroundColour;

        if (! button.isEnabled())
            base = base.withAlpha (0.45f);
        else if (shouldDrawButtonAsDown)
            base = base.darker (0.15f);
        else if (shouldDrawButtonAsHighlighted)
            base = base.brighter (0.10f);

        g.setColour (base);
        g.fillRoundedRectangle (bounds, 6.0f);

        auto isPrimary = (backgroundColour == palette::accent);
        if (! isPrimary)
        {
            g.setColour (palette::border.withAlpha (button.isEnabled() ? 0.95f : 0.4f));
            g.drawRoundedRectangle (bounds, 6.0f, 1.0f);
        }
    }

    juce::Font getTextButtonFont (juce::TextButton& button, int buttonHeight) override
    {
        if (button.getProperties()["flintLink"])
            return juce::Font (juce::FontOptions (juce::jmin (12.0f, (float) buttonHeight * 0.55f), juce::Font::underlined));
        return juce::Font (juce::FontOptions (juce::jmin (13.0f, (float) buttonHeight * 0.58f), juce::Font::bold));
    }

    void fillTextEditorBackground (juce::Graphics& g, int width, int height, juce::TextEditor& te) override
    {
        g.setColour (te.findColour (juce::TextEditor::backgroundColourId));
        g.fillRoundedRectangle (0.0f, 0.0f, (float) width, (float) height, 6.0f);
    }

    void drawTextEditorOutline (juce::Graphics& g, int width, int height, juce::TextEditor& te) override
    {
        auto colour = te.hasKeyboardFocus (true)
                          ? te.findColour (juce::TextEditor::focusedOutlineColourId)
                          : te.findColour (juce::TextEditor::outlineColourId);
        g.setColour (colour);
        g.drawRoundedRectangle (0.5f, 0.5f, (float) width - 1.0f, (float) height - 1.0f, 6.0f, 1.0f);
    }

    void drawTabButton (juce::TabBarButton& button, juce::Graphics& g, bool isMouseOver, bool /*isMouseDown*/) override
    {
        const auto area = button.getActiveArea();
        const bool isFront = button.isFrontTab();

        g.setColour (isFront ? palette::bgSurface : (isMouseOver ? palette::bgElevated.withAlpha (0.6f) : palette::bgDark));
        g.fillRect (area);

        if (isFront)
        {
            g.setColour (palette::accent);
            g.fillRect (area.getX(), area.getBottom() - 2, area.getWidth(), 2);
        }

        g.setColour (isFront ? palette::textPrimary : palette::textSecondary);
        g.setFont (juce::Font (juce::FontOptions (13.0f, isFront ? juce::Font::bold : juce::Font::plain)));
        g.drawFittedText (button.getButtonText(), area.reduced (8, 2), juce::Justification::centred, 1);
    }

    void drawTabAreaBehindFrontButton (juce::TabbedButtonBar& bar, juce::Graphics& g, int w, int h) override
    {
        juce::ignoreUnused (bar);
        g.setColour (palette::border);
        g.fillRect (0, h - 1, w, 1);
    }

    void drawScrollbar (juce::Graphics& g,
                        juce::ScrollBar& sb,
                        int x, int y, int width, int height,
                        bool isScrollbarVertical,
                        int thumbStartPosition,
                        int thumbSize,
                        bool isMouseOver,
                        bool isMouseDown) override
    {
        juce::ignoreUnused (sb);
        if (thumbSize <= 0)
            return;

        auto colour = palette::border.brighter (isMouseDown ? 0.55f : (isMouseOver ? 0.35f : 0.15f));
        g.setColour (colour);
        if (isScrollbarVertical)
            g.fillRoundedRectangle ((float) x + 2.0f, (float) thumbStartPosition, (float) width - 4.0f, (float) thumbSize, 3.0f);
        else
            g.fillRoundedRectangle ((float) thumbStartPosition, (float) y + 2.0f, (float) thumbSize, (float) height - 4.0f, 3.0f);
    }
};

inline void stylePrimaryButton (juce::TextButton& b)
{
    b.setColour (juce::TextButton::buttonColourId, palette::accent);
    b.setColour (juce::TextButton::textColourOffId, palette::bgDark);
    b.setColour (juce::TextButton::textColourOnId, palette::bgDark);
}

inline void styleDangerButton (juce::TextButton& b)
{
    b.setColour (juce::TextButton::buttonColourId, palette::danger.withAlpha (0.20f));
    b.setColour (juce::TextButton::textColourOffId, palette::danger.brighter (0.25f));
}

inline void styleSecondaryButton (juce::TextButton& b)
{
    b.setColour (juce::TextButton::buttonColourId, palette::bgElevated);
    b.setColour (juce::TextButton::textColourOffId, palette::textPrimary);
}

/** Low-emphasis action drawn as underlined text, for a choice that must not compete with the
    main button next to it (e.g. "Open a copy" next to "Pull"). */
inline void styleLinkButton (juce::TextButton& b)
{
    b.getProperties().set ("flintLink", true);
    b.setColour (juce::TextButton::buttonColourId, juce::Colours::transparentBlack);
    b.setColour (juce::TextButton::textColourOffId, palette::textSecondary);
}

} // namespace flint
