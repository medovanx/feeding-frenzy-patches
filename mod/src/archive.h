// Read-only access to FFArchive.saf, and the fish sprites the overlay draws.
#pragma once
#include <windows.h>
#include <string>
#include <vector>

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

}  // namespace sprites
