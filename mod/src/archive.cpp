#include "archive.h"

#include <wincodec.h>
#include <algorithm>
#include <cstdint>
#include <fstream>
#include <map>
#include <mutex>
#include <thread>

#include "log.h"

#pragma comment(lib, "windowscodecs.lib")

namespace archive {

namespace {
struct Entry {
    uint32_t off, size;
};
std::string g_data;
std::map<std::string, Entry> g_toc;
std::map<std::string, std::string> g_species;

std::string Norm(std::string s) {
    for (auto& c : s) {
        if (c == '\\') c = '/';
        c = (char)tolower((unsigned char)c);
    }
    return s;
}

std::string Attr(const std::string& xml, const std::string& tagStart, const std::string& name) {
    size_t t = tagStart.empty() ? 0 : xml.find(tagStart);
    if (t == std::string::npos) return "";
    size_t end = xml.find('>', t);
    std::string key = name + "=\"";
    size_t a = xml.find(key, t);
    if (a == std::string::npos || (end != std::string::npos && a > end && !tagStart.empty())) return "";
    a += key.size();
    size_t b = xml.find('"', a);
    return b == std::string::npos ? "" : xml.substr(a, b - a);
}

void BuildSpecies() {
    for (auto& kv : g_toc) {
        const std::string& name = kv.first;
        if (name.rfind("config/stages/", 0) != 0 || name.size() < 10 || name.substr(name.size() - 10) != "/stage.xml") continue;
        std::string xml;
        if (!Read(name, xml)) continue;
        std::string friendly = Attr(xml, "<stage", "friendlyName");
        std::string cfg = Attr(xml, "<playerFish", "config");
        if (friendly.empty() || cfg.empty()) continue;
        std::string fishXml;
        if (!Read(Norm(cfg), fishXml)) continue;
        std::string anim = Norm(Attr(fishXml, "<playerFish", "animPath"));
        if (anim.empty()) continue;
        if (anim.back() != '/') anim += '/';
        g_species[friendly] = anim;
    }
    LOG("archive: %u stages mapped to player fish", (unsigned)g_species.size());
}
}  // namespace

bool Open(const std::wstring& path) {
    std::ifstream f(path, std::ios::binary);
    if (!f) return false;
    g_data.assign(std::istreambuf_iterator<char>(f), {});
    if (g_data.size() < 12 || g_data.compare(0, 4, "FFAS") != 0) return false;
    auto u32 = [&](size_t p) { return *(const uint32_t*)(g_data.data() + p); };
    size_t toc = u32(8);
    uint32_t count = u32(toc + 20);
    size_t p = toc + 24;
    for (uint32_t i = 0; i < count && p + 26 <= g_data.size(); i++) {
        Entry e{u32(p), u32(p + 4)};
        uint16_t len = *(const uint16_t*)(g_data.data() + p + 24);
        std::string name(g_data.data() + p + 26, len ? len - 1 : 0);
        g_toc[Norm(name)] = e;
        p += 26 + len;
    }
    LOG("archive: %u files", (unsigned)g_toc.size());
    BuildSpecies();
    return true;
}

bool Read(const std::string& name, std::string& out) {
    auto it = g_toc.find(Norm(name));
    if (it == g_toc.end()) return false;
    out.assign(g_data, it->second.off, it->second.size);
    return true;
}

std::vector<std::string> List(const std::string& prefix) {
    std::vector<std::string> out;
    std::string p = Norm(prefix);
    for (auto it = g_toc.lower_bound(p); it != g_toc.end() && it->first.rfind(p, 0) == 0; ++it) out.push_back(it->first);
    return out;
}

std::string SpeciesForStage(const std::string& friendlyName) {
    auto it = g_species.find(friendlyName);
    return it == g_species.end() ? "resources/angelfish/" : it->second;
}

}  // namespace archive

namespace sprites {

namespace {
std::mutex g_lock;
std::map<std::string, std::vector<Frame>> g_ready;
std::map<std::string, bool> g_loading;

HBITMAP MakeDib(int w, int h, void** bits) {
    BITMAPINFO bi{};
    bi.bmiHeader.biSize = sizeof(bi.bmiHeader);
    bi.bmiHeader.biWidth = w;
    bi.bmiHeader.biHeight = -h;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB;
    return CreateDIBSection(nullptr, &bi, DIB_RGB_COLORS, bits, nullptr, 0);
}

// Decode an image file to 32-bit BGRA (straight alpha).
bool DecodeBgra(IWICImagingFactory* wic, const std::string& file, std::vector<uint32_t>& px, UINT& w, UINT& h) {
    IWICStream* stream = nullptr;
    IWICBitmapDecoder* dec = nullptr;
    IWICBitmapFrameDecode* frame = nullptr;
    IWICFormatConverter* conv = nullptr;
    bool ok = false;
    if (SUCCEEDED(wic->CreateStream(&stream)) &&
        SUCCEEDED(stream->InitializeFromMemory((BYTE*)file.data(), (DWORD)file.size())) &&
        SUCCEEDED(wic->CreateDecoderFromStream(stream, nullptr, WICDecodeMetadataCacheOnLoad, &dec)) &&
        SUCCEEDED(dec->GetFrame(0, &frame)) && SUCCEEDED(wic->CreateFormatConverter(&conv)) &&
        SUCCEEDED(conv->Initialize(frame, GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, nullptr, 0,
                                   WICBitmapPaletteTypeCustom)) &&
        SUCCEEDED(conv->GetSize(&w, &h))) {
        px.resize((size_t)w * h);
        ok = SUCCEEDED(conv->CopyPixels(nullptr, w * 4, w * h * 4, (BYTE*)px.data()));
    }
    if (conv) conv->Release();
    if (frame) frame->Release();
    if (dec) dec->Release();
    if (stream) stream->Release();
    return ok;
}

// A frame is a colour JPEG ("swim_cycle.N.jpg") and a grey mask ("_swim_cycle.N.png")
// whose brightness is the opacity, as the game draws them.
bool MakeFrame(IWICImagingFactory* wic, const std::string& jpg, const std::string& mask, Frame& out) {
    std::vector<uint32_t> col, msk;
    UINT w = 0, h = 0, mw = 0, mh = 0;
    if (!DecodeBgra(wic, jpg, col, w, h)) return false;
    bool haveMask = !mask.empty() && DecodeBgra(wic, mask, msk, mw, mh) && mw == w && mh == h;
    void* bits = nullptr;
    void* mbits = nullptr;
    out.bmp = MakeDib(w, h, &bits);
    out.mirrored = MakeDib(w, h, &mbits);
    if (!out.bmp || !out.mirrored) return false;
    auto* d = (uint32_t*)bits;
    for (UINT i = 0; i < w * h; i++) {
        uint32_t c = col[i];
        uint32_t a = haveMask ? (msk[i] >> 8) & 0xff : c >> 24;
        uint32_t r = ((c >> 16) & 0xff) * a / 255, g = ((c >> 8) & 0xff) * a / 255, b = (c & 0xff) * a / 255;
        d[i] = (a << 24) | (r << 16) | (g << 8) | b;
    }
    auto* m = (uint32_t*)mbits;
    for (UINT y = 0; y < h; y++)
        for (UINT x = 0; x < w; x++) m[y * w + x] = d[y * w + (w - 1 - x)];
    out.w = (int)w;
    out.h = (int)h;
    return true;
}

int FrameNumber(const std::string& name) {
    // "..._swim_cycle.12.png" -> 12
    size_t dot = name.rfind('.');
    size_t prev = name.rfind('.', dot - 1);
    if (dot == std::string::npos || prev == std::string::npos) return 0;
    return atoi(name.substr(prev + 1, dot - prev - 1).c_str());
}

void Load(std::string animPath) {
    CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    IWICImagingFactory* wic = nullptr;
    std::vector<Frame> frames;
    if (SUCCEEDED(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&wic)))) {
        auto names = archive::List(animPath + "swim/");
        std::vector<std::string> colours;
        for (auto& n : names) {
            size_t slash = n.rfind('/');
            std::string base = n.substr(slash + 1);
            if (base.size() > 4 && base[0] != '_' && (base.substr(base.size() - 4) == ".jpg" || base.substr(base.size() - 4) == ".png"))
                colours.push_back(n);
        }
        std::sort(colours.begin(), colours.end(),
                  [](const std::string& a, const std::string& b) { return FrameNumber(a) < FrameNumber(b); });
        for (auto& n : colours) {
            size_t slash = n.rfind('/');
            std::string maskName = n.substr(0, slash + 1) + "_" + n.substr(slash + 1, n.size() - slash - 5) + ".png";
            std::string jpg, mask;
            Frame fr;
            if (!archive::Read(n, jpg)) continue;
            archive::Read(maskName, mask);
            if (MakeFrame(wic, jpg, mask, fr)) frames.push_back(fr);
        }
        wic->Release();
    }
    LOG("sprites: %s -> %u swim frames", animPath.c_str(), (unsigned)frames.size());
    std::lock_guard<std::mutex> g(g_lock);
    g_ready[animPath] = std::move(frames);
}
}  // namespace

const std::vector<Frame>* Swim(const std::string& animPath) {
    std::lock_guard<std::mutex> g(g_lock);
    auto it = g_ready.find(animPath);
    if (it != g_ready.end()) return &it->second;
    if (!g_loading[animPath]) {
        g_loading[animPath] = true;
        std::thread(Load, animPath).detach();
    }
    return nullptr;
}

}  // namespace sprites
