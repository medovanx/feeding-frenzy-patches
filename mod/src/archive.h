// Read-only access to FFArchive.saf, and the fish sprites the overlay draws.
#pragma once
#include <windows.h>
#include <string>
#include <vector>
#include <cstdint>
#include <utility>

namespace archive {

bool Open(const std::wstring& path);
bool Read(const std::string& name, std::string& out);   // name like "config/fish/angelplayer.xml"
std::vector<std::string> List(const std::string& prefix);

// Stage friendly name ("Stage 1: Small Fish, Small Pond") -> player animPath ("resources/angelfish/").
std::string SpeciesForStage(const std::string& friendlyName);

}  // namespace archive

namespace sprites {

struct Frame {
    HBITMAP bmp = nullptr;      // 32-bit premultiplied BGRA DIB
    HBITMAP mirrored = nullptr; // the same, flipped left-right
    int w = 0, h = 0;
};

// Swim frames of a species (animPath), loaded on first use. Empty while loading or on failure.
const std::vector<Frame>* Swim(const std::string& animPath);
// Any of a species' animations: "swim", "turn", "eat", "idle".
const std::vector<Frame>* Anim(const std::string& animPath, const std::string& set);

// Recolour one pixel (straight alpha) towards tint, keeping its light and shade: the
// fish's markings and eye stay, its colours become shades of the tint.
void Colorize(uint8_t& r, uint8_t& g, uint8_t& b, COLORREF tint);
// A frame recoloured with Colorize (made on first use, then kept).
const Frame& Tinted(const Frame& f, COLORREF tint);

// One of the game's bitmap fonts (an XML glyph table and a PNG of white letters).
struct Font {
    HBITMAP bmp = nullptr;   // premultiplied BGRA
    int height = 0;
    struct Glyph {
        int x, y, a, b, c;
    };
    Glyph glyphs[256] = {};
    bool ok = false;
    int w = 0, h = 0;
    std::vector<uint32_t> pixels;            // the letters as drawn (premultiplied)
    mutable std::vector<std::pair<COLORREF, HBITMAP>> tinted;
};

// Loads on first use (on the calling thread; fonts are small). Null if missing.
const Font* LoadFont(const std::string& xmlPath);

// Width in pixels of s in font f.
int TextWidth(const Font* f, const std::string& s);

// Draw s with its top-left at (x, y), tinted by tint (white = as drawn).
void DrawString(HDC dc, const Font* f, int x, int y, const std::string& s, COLORREF tint, BYTE alpha = 255);

}  // namespace sprites
