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

void Load(std::string key) {
    std::string animPath = key.substr(0, key.find('|'));
    std::string set = key.substr(key.find('|') + 1);
    CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    IWICImagingFactory* wic = nullptr;
    std::vector<Frame> frames;
    if (SUCCEEDED(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&wic)))) {
        auto names = archive::List(animPath + set + "/");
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
    LOG("sprites: %s%s -> %u frames", animPath.c_str(), set.c_str(), (unsigned)frames.size());
    std::lock_guard<std::mutex> g(g_lock);
    g_ready[key] = std::move(frames);
}
}  // namespace

namespace {
std::map<std::string, Font*> g_fonts;
}

const Font* LoadFont(const std::string& xmlPath) {
    auto it = g_fonts.find(xmlPath);
    if (it != g_fonts.end()) return it->second->ok ? it->second : nullptr;
    Font* f = new Font();
    g_fonts[xmlPath] = f;
    std::string xml, png;
    if (!archive::Read(xmlPath, xml)) return nullptr;
    size_t ip = xml.find("image=\"");
    if (ip == std::string::npos) return nullptr;
    ip += 7;
    std::string imgPath = xml.substr(ip, xml.find('"', ip) - ip);
    if (!archive::Read(imgPath, png)) return nullptr;
    size_t hp = xml.find("height=\"");
    f->height = hp == std::string::npos ? 20 : atoi(xml.c_str() + hp + 8);

    CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    IWICImagingFactory* wic = nullptr;
    if (FAILED(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&wic)))) return nullptr;
    std::vector<uint32_t> px;
    UINT w = 0, h = 0;
    bool ok = DecodeBgra(wic, png, px, w, h);
    wic->Release();
    if (!ok) return nullptr;
    void* bits = nullptr;
    f->bmp = MakeDib(w, h, &bits);
    if (!f->bmp) return nullptr;
    auto* d = (uint32_t*)bits;
    for (UINT i = 0; i < w * h; i++) {
        uint32_t c = px[i], a = c >> 24;
        d[i] = (a << 24) | ((((c >> 16) & 0xff) * a / 255) << 16) | ((((c >> 8) & 0xff) * a / 255) << 8) | ((c & 0xff) * a / 255);
    }
    f->w = (int)w;
    f->h = (int)h;
    f->pixels.assign(d, d + w * h);
    // Glyphs are packed row by row, each cell b+2 wide; rows are height+2 high.
    int row = -1, x = 0;
    size_t pos = 0;
    while ((pos = xml.find('<', pos)) != std::string::npos) {
        if (xml.compare(pos, 4, "<!--") == 0 && xml.find("row", pos) < xml.find("-->", pos)) {
            row++;
            x = 0;
            pos += 4;
            continue;
        }
        if (xml.compare(pos, 6, "<glyph") == 0 && row >= 0) {
            size_t end = xml.find('>', pos);
            std::string tag = xml.substr(pos, end - pos);
            auto num = [&](const char* k) {
                size_t q = tag.find(std::string(k) + "=\"");
                return q == std::string::npos ? 0 : atoi(tag.c_str() + q + strlen(k) + 2);
            };
            int ch = num("char"), a = num("a"), b = num("b"), c = num("c");
            if (ch >= 0 && ch < 256) f->glyphs[ch] = {x, row * (f->height + 2), a, b, c};
            x += b + 2;
        }
        pos++;
    }
    f->ok = true;
    return f;
}

int TextWidth(const Font* f, const std::string& s) {
    if (!f) return 0;
    int w = 0;
    for (unsigned char ch : s) {
        const auto& g = f->glyphs[ch];
        w += g.a + g.b + g.c;
    }
    return w;
}

void DrawString(HDC dc, const Font* f, int x, int y, const std::string& s, COLORREF tint, BYTE alpha) {
    if (!f) return;
    HBITMAP bmp = f->bmp;
    if (tint != RGB(255, 255, 255)) {
        bmp = nullptr;
        for (auto& t : f->tinted)
            if (t.first == tint) bmp = t.second;
        if (!bmp) {
            void* bits = nullptr;
            bmp = MakeDib(f->w, f->h, &bits);
            auto* d = (uint32_t*)bits;
            uint32_t tr = GetRValue(tint), tg = GetGValue(tint), tb = GetBValue(tint);
            for (size_t i = 0; i < f->pixels.size(); i++) {
                uint32_t c = f->pixels[i];
                d[i] = (c & 0xff000000) | ((((c >> 16) & 0xff) * tr / 255) << 16) | ((((c >> 8) & 0xff) * tg / 255) << 8) |
                       ((c & 0xff) * tb / 255);
            }
            f->tinted.push_back({tint, bmp});
        }
    }
    HDC mem = CreateCompatibleDC(dc);
    HGDIOBJ old = SelectObject(mem, bmp);
    // Tinting: draw the letters, then multiply their colour (only where the letters are).
    BLENDFUNCTION bf{AC_SRC_OVER, 0, alpha, AC_SRC_ALPHA};
    int pen = x;
    for (unsigned char ch : s) {
        const auto& g = f->glyphs[ch];
        if (g.b > 0 && ch != ' ')
            AlphaBlend(dc, pen + g.a - 1, y, g.b + 2, f->height + 2, mem, g.x, g.y, g.b + 2, f->height + 2, bf);
        pen += g.a + g.b + g.c;
    }
    SelectObject(mem, old);
    DeleteDC(mem);
}

const std::vector<Frame>* Anim(const std::string& animPath, const std::string& set) {
    std::string key = animPath + "|" + set;
    std::lock_guard<std::mutex> g(g_lock);
    auto it = g_ready.find(key);
    if (it != g_ready.end()) return &it->second;
    if (!g_loading[key]) {
        g_loading[key] = true;
        std::thread(Load, key).detach();
    }
    return nullptr;
}

const std::vector<Frame>* Swim(const std::string& animPath) { return Anim(animPath, "swim"); }

void Colorize(uint8_t& r, uint8_t& g, uint8_t& b, COLORREF tint) {
    // Like a paint program's Colorize: the pixel's brightness picks a shade of the tint
    // (dark -> black, middle -> the tint, bright -> white); a little of the original stays.
    float l = (0.299f * r + 0.587f * g + 0.114f * b) / 255.f;
    const float keep = 0.2f;
    auto ch = [&](uint8_t& c, float t) {
        float v = l < 0.5f ? t * 2 * l : t + (1 - t) * (2 * l - 1);
        float out = (1 - keep) * v * 255.f + keep * c;
        c = (uint8_t)(out < 0 ? 0 : out > 255 ? 255 : out + 0.5f);
    };
    ch(r, GetRValue(tint) / 255.f);
    ch(g, GetGValue(tint) / 255.f);
    ch(b, GetBValue(tint) / 255.f);
}

namespace {
std::map<std::pair<HBITMAP, COLORREF>, Frame> g_tinted;

HBITMAP TintDib(HBITMAP src, int w, int h, COLORREF tint) {
    DIBSECTION ds{};
    if (!GetObject(src, sizeof ds, &ds) || !ds.dsBm.bmBits) return src;
    void* bits = nullptr;
    HBITMAP out = MakeDib(w, h, &bits);
    if (!out) return src;
    const auto* s = (const uint32_t*)ds.dsBm.bmBits;
    auto* d = (uint32_t*)bits;
    for (int i = 0; i < w * h; i++) {
        uint32_t c = s[i], a = c >> 24;
        if (!a) {
            d[i] = 0;
            continue;
        }
        // Premultiplied: undo it, recolour, premultiply again.
        uint8_t r = (uint8_t)std::min<uint32_t>(255, ((c >> 16) & 0xff) * 255 / a);
        uint8_t g = (uint8_t)std::min<uint32_t>(255, ((c >> 8) & 0xff) * 255 / a);
        uint8_t b = (uint8_t)std::min<uint32_t>(255, (c & 0xff) * 255 / a);
        Colorize(r, g, b, tint);
        d[i] = (a << 24) | ((r * a / 255) << 16) | ((g * a / 255) << 8) | (b * a / 255);
    }
    return out;
}
}  // namespace

const Frame& Tinted(const Frame& f, COLORREF tint) {
    auto key = std::make_pair(f.bmp, tint);
    auto it = g_tinted.find(key);
    if (it != g_tinted.end()) return it->second;
    Frame t = f;
    t.bmp = TintDib(f.bmp, f.w, f.h, tint);
    t.mirrored = TintDib(f.mirrored, f.w, f.h, tint);
    return g_tinted[key] = t;
}

}  // namespace sprites
