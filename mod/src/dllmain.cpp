// ffmod.dll: online play for Feeding Frenzy.
//
// FeedingFrenzy.exe (patched by tools/patch.py) loads this DLL before it starts. The DLL
// hooks two virtual functions by replacing their vtable slots:
//   App::onAction(std::string)  - menu buttons; adds the "online*" actions and keeps two
//                                 connected games starting stages together
//   DDrawDisplay::present()     - every frame; runs the online session and draws the other
//                                 player's fish over the picture just before it is shown
#include <windows.h>

#include <cmath>
#include <cstdarg>
#include <cstdio>
#include <string>
#include <share.h>

#include "archive.h"
#include "game.h"
#include "log.h"
#include "net.h"

#pragma comment(lib, "msimg32.lib")

namespace {

std::wstring g_dir;          // the game folder
FILE* g_log = nullptr;
std::string g_name = "Player";
std::string g_hostAddress;   // from ffmod.ini; empty = find on the LAN
std::string g_auto;          // FFMOD_AUTO=host|join: drive the menus by itself (for tests)

game::ActionFn g_origAction = nullptr;
game::ActionFn g_origStageAction = nullptr;   // the stage screens' buttons (Continue, Next Stage...)
game::PresentFn g_origPresent = nullptr;
void* g_onlineScreen = nullptr;
bool g_onlineShown = false;
bool g_runningRemote = false;   // an action the other side asked for is being run
DWORD g_firstFrame = 0;
DWORD g_lastSend = 0;
std::string g_toast;
DWORD g_toastUntil = 0;

const char* const kSharedActions[] = {"newGame", "timeGame", "stageStart", "nextStage"};

bool IsShared(const std::string& a) {
    for (auto* s : kSharedActions)
        if (a == s) return true;
    return false;
}

void Toast(const std::string& s, DWORD ms = 3000) {
    g_toast = s;
    g_toastUntil = GetTickCount() + ms;
}

void RunAction(const std::string& action);

// ---- online screen ----------------------------------------------------------------

void ShowOnline() {
    if (!g_onlineScreen) g_onlineScreen = game::LoadScreen("config\\onlineScreen.xml");
    if (!g_onlineScreen) {
        LOG("could not load the online screen");
        return;
    }
    game::ShowScreen(game::App(), g_onlineScreen, 0.2f);
    g_onlineShown = true;
}

void HideOnline() {
    if (g_onlineScreen && g_onlineShown) game::HideScreen(game::App(), g_onlineScreen, 0.1f);
    g_onlineShown = false;
}

// Returns true when the action was handled here and must not reach the game.
bool OnAction(const std::string& a) {
    if (a == "online") {
        ShowOnline();
        return true;
    }
    if (a == "onlineHost") {
        net::HostStart(g_name);
        return true;
    }
    if (a == "onlineJoin") {
        net::JoinStart(g_name, g_hostAddress);
        return true;
    }
    if (a == "onlineLeave") {
        net::Stop();
        return true;
    }
    if (a == "onlineBack") {
        HideOnline();
        return true;
    }
    if (net::Connected() && IsShared(a) && !g_runningRemote) {
        if (net::GetRole() == net::Role::Guest) {
            Toast(net::PeerName() + " (the host) starts the game");
            return true;
        }
        net::SendAction(a);
    }
    if (IsShared(a)) HideOnline();
    return false;
}

void __fastcall ActionHook(void* self, void* /*edx*/, game::Str action) {
    std::string a = action.c_str();
    LOG("action: %s%s", a.c_str(), g_runningRemote ? " (from the other player)" : "");
    if (OnAction(a)) {
        game::DestroyStr(action);
        return;
    }
    g_origAction(self, action);   // the game frees the string
}

// The stage screens (stage start, stage complete, game over) report their buttons to
// their own listener, StageScreen::onAction (0x429c50). It only uses the stage manager
// it was made for (at +0x14), so another player's click can be run with a stand-in.
bool IsStageAction(const std::string& a) { return a == "stageStart" || a == "nextStage"; }

void __fastcall StageActionHook(void* self, void* /*edx*/, game::Str action) {
    std::string a = action.c_str();
    LOG("stage action: %s%s", a.c_str(), g_runningRemote ? " (from the other player)" : "");
    if (net::Connected() && IsShared(a) && !g_runningRemote) {
        if (net::GetRole() == net::Role::Guest) {
            Toast(net::PeerName() + " (the host) starts the stage");
            game::DestroyStr(action);
            return;
        }
        net::SendAction(a);
    }
    g_origStageAction(self, action);
}

void RunAction(const std::string& action) {
    if (IsStageAction(action)) {
        void* stageMgr = game::Field<void*>(game::App(), game::kAppStage);
        if (!stageMgr) return;
        alignas(8) char standIn[0x40] = {};
        *(void**)(standIn + 0x14) = stageMgr;
        StageActionHook(standIn, nullptr, game::MakeStr(action.c_str()));
        return;
    }
    ActionHook((char*)game::App() + 0xc, nullptr, game::MakeStr(action.c_str()));
}

// ---- drawing ----------------------------------------------------------------------

std::string FormatScore(int v) {
    std::string s = std::to_string(v < 0 ? -v : v);
    for (int i = (int)s.size() - 3; i > 0; i -= 3) s.insert(i, ",");
    return v < 0 ? "-" + s : s;
}

void DrawText(HDC dc, int x, int y, const std::string& s, COLORREF col, int size, bool center, bool right = false) {
    HFONT f = CreateFontA(-size, 0, 0, 0, FW_BOLD, 0, 0, 0, ANSI_CHARSET, 0, 0, ANTIALIASED_QUALITY, 0, "Verdana");
    HGDIOBJ old = SelectObject(dc, f);
    SetBkMode(dc, TRANSPARENT);
    SetTextAlign(dc, center ? TA_CENTER : right ? TA_RIGHT : TA_LEFT);
    SetTextColor(dc, RGB(10, 30, 50));
    for (int dx = -1; dx <= 1; dx++)
        for (int dy = -1; dy <= 1; dy++)
            if (dx || dy) TextOutA(dc, x + dx, y + dy, s.c_str(), (int)s.size());
    SetTextColor(dc, col);
    TextOutA(dc, x, y, s.c_str(), (int)s.size());
    SelectObject(dc, old);
    DeleteObject(f);
}

void DrawGhost(HDC dc, const net::FishState& r) {
    void* stage = game::Stage();
    if (!stage) return;
    const auto* frames = sprites::Swim(archive::SpeciesForStage(r.stage));
    if (!frames || frames->empty()) return;
    void* layer = game::Field<void*>(stage, game::kStageLayer);
    float ox = layer ? game::Field<float>(layer, game::kPosX) : 0.f;
    float oy = layer ? game::Field<float>(layer, game::kPosY) : 0.f;
    const auto& fr = (*frames)[(GetTickCount() / 33) % frames->size()];
    float s = fabsf(r.sy) > 0.01f ? fabsf(r.sy) : 0.4f;
    int w = (int)(fr.w * s), h = (int)(fr.h * s);
    // Ease towards the last position received (updates come 20 times a second).
    static float dx = 0, dy = 0;
    if (fabsf(r.x - dx) > 150 || fabsf(r.y - dy) > 150) {
        dx = r.x;
        dy = r.y;
    } else {
        dx += (r.x - dx) * 0.35f;
        dy += (r.y - dy) * 0.35f;
    }
    int cx = (int)(dx + ox), cy = (int)(dy + oy);
    HDC mem = CreateCompatibleDC(dc);
    HGDIOBJ old = SelectObject(mem, r.sx < 0 ? fr.mirrored : fr.bmp);
    BLENDFUNCTION bf{AC_SRC_OVER, 0, 170, AC_SRC_ALPHA};
    AlphaBlend(dc, cx - w / 2, cy - h / 2, w, h, mem, 0, 0, fr.w, fr.h, bf);
    SelectObject(mem, old);
    DeleteDC(mem);
    DrawText(dc, cx, cy - h / 2 - 16, net::PeerName(), RGB(255, 236, 140), 12, true);
    static bool logged = false;
    if (!logged) {
        LOG("drawing the other player's fish (%s at %.0f,%.0f)", r.stage, r.x, r.y);
        logged = true;
    }
}

void DrawOverlay(void* display) {
    void* surf = game::Field<void*>(display, game::kBackSurface);
    if (!surf) return;
    using GetDCFn = HRESULT(__stdcall*)(void*, HDC*);
    using ReleaseDCFn = HRESULT(__stdcall*)(void*, HDC);
    void** vt = *(void***)surf;
    HDC dc = nullptr;
    if (FAILED(((GetDCFn)vt[0x44 / 4])(surf, &dc)) || !dc) return;

    if (g_onlineShown) {
        DrawText(dc, 427, 258, net::Status(), RGB(255, 255, 255), 15, true);
        if (net::Connected())
            DrawText(dc, 427, 282, "Start New Game or Time Attack from the main menu", RGB(255, 236, 140), 13, true);
    } else if (net::GetRole() != net::Role::None) {
        std::string line = net::Connected() ? "Online with " + net::PeerName() : net::Status();
        DrawText(dc, 427, 462, line, net::Connected() ? RGB(170, 255, 170) : RGB(255, 220, 160), 12, true);
    }

    net::FishState r;
    uint32_t age;
    void* stage = game::Stage();
    if (stage && net::Connected() && net::Remote(r, age) && age < 2000 && r.alive) {
        const game::Str& name = *(game::Str*)((char*)stage + game::kStageName);
        if (r.stage == std::string(name.c_str())) DrawGhost(dc, r);
    }
    if (stage && net::Connected() && net::Remote(r, age)) {
        char line[96];
        sprintf_s(line, "%s: %s", net::PeerName().c_str(), FormatScore(r.score).c_str());
        DrawText(dc, 842, 90, line, RGB(255, 236, 140), 14, false, true);
    }
    if (GetTickCount() < g_toastUntil) DrawText(dc, 427, 230, g_toast, RGB(255, 236, 140), 16, true);

    ((ReleaseDCFn)vt[0x68 / 4])(surf, dc);
}

// ---- every frame ------------------------------------------------------------------

void SendMyState() {
    DWORD now = GetTickCount();
    if (now - g_lastSend < 50) return;
    g_lastSend = now;
    net::FishState s{};
    void* stage = game::Stage();
    void* p = stage ? game::Field<void*>(stage, game::kStagePlayer) : nullptr;
    if (p) {
        const game::Str& name = *(game::Str*)((char*)stage + game::kStageName);
        strncpy_s(s.stage, name.c_str(), _TRUNCATE);
        s.x = game::Field<float>(p, game::kPosX);
        s.y = game::Field<float>(p, game::kPosY);
        s.sx = game::Field<float>(p, game::kScaleX);
        s.sy = game::Field<float>(p, game::kScaleY);
        s.alive = fabsf(s.sy) > 0.01f;
    }
    s.score = game::Score();
    net::SendState(s);
}

// Log once per stage when the player's fish starts moving (the stage is really running).
void WatchStage() {
    static float lx = 0, ly = 0;
    static bool playing = false;
    void* p = game::Player();
    if (!p) {
        playing = false;
        return;
    }
    float x = game::Field<float>(p, game::kPosX), y = game::Field<float>(p, game::kPosY);
    if (!playing && (fabsf(x - lx) > 0.5f || fabsf(y - ly) > 0.5f) && lx != 0) {
        playing = true;
        const game::Str& name = *(game::Str*)((char*)game::Stage() + game::kStageName);
        LOG("playing: %s", name.c_str());
    }
    static DWORD since = 0;
    if (!playing) since = 0;
    else if (!since) since = GetTickCount();
    else if (since != 1 && GetTickCount() - since > 4000) {
        net::FishState r;
        uint32_t age;
        if (net::Remote(r, age)) {
            LOG("scores: mine %d, %s's %d (update %u ms old)", game::Score(), net::PeerName().c_str(), r.score, age);
            since = 1;
        }
    }
    lx = x;
    ly = y;
}

void AutoPilot() {
    // FFMOD_AUTO=host|join: used by tools/test_online.py to play both sides on one PC.
    DWORD t = GetTickCount() - g_firstFrame;
    static int step = 0;
    if (step == 0 && t > 4000) {
        RunAction("online");
        step = 1;
    } else if (step == 1 && t > 5000) {
        RunAction(g_auto == "host" ? "onlineHost" : "onlineJoin");
        step = 2;
    } else if (step == 2 && g_auto == "host" && net::Connected() && t > 9000) {
        RunAction("onlineBack");
        RunAction("newGame");
        step = 3;
    } else if (step == 3 && g_auto == "host" && t > 14000) {
        RunAction("stageStart");
        step = 4;
    }
}

void __fastcall PresentHook(void* display, void* /*edx*/) {
    if (!g_firstFrame) g_firstFrame = GetTickCount();
    std::string a;
    while (net::PopAction(a)) {
        g_runningRemote = true;
        RunAction(a);
        g_runningRemote = false;
    }
    if (!g_auto.empty()) AutoPilot();
    if (net::Connected()) SendMyState();
    WatchStage();
    DrawOverlay(display);
    g_origPresent(display);
}

// ---- setup ------------------------------------------------------------------------

void* SwapSlot(uintptr_t slot, void* fn) {
    DWORD old;
    VirtualProtect((void*)slot, 4, PAGE_READWRITE, &old);
    void* prev = *(void**)slot;
    *(void**)slot = fn;
    VirtualProtect((void*)slot, 4, old, &old);
    return prev;
}

void Init(HMODULE self) {
    wchar_t path[MAX_PATH];
    GetModuleFileNameW(nullptr, path, MAX_PATH);
    g_dir = path;
    g_dir = g_dir.substr(0, g_dir.find_last_of(L"\\/") + 1);
    g_log = _wfsopen((g_dir + L"ffmod.log").c_str(), L"w", _SH_DENYNO);

    char ini[MAX_PATH];
    WideCharToMultiByte(CP_ACP, 0, (g_dir + L"ffmod.ini").c_str(), -1, ini, MAX_PATH, nullptr, nullptr);
    char buf[256];
    DWORD nameLen = sizeof buf;
    if (!GetUserNameA(buf, &nameLen)) strcpy_s(buf, "Player");
    char v[256];
    GetPrivateProfileStringA("online", "name", buf, v, sizeof v, ini);
    g_name = v;
    GetPrivateProfileStringA("online", "host", "", v, sizeof v, ini);
    g_hostAddress = v;
    if (GetEnvironmentVariableA("FFMOD_AUTO", v, sizeof v)) g_auto = v;
    if (GetEnvironmentVariableA("FFMOD_NAME", v, sizeof v)) g_name = v;
    if (GetEnvironmentVariableA("FFMOD_HOST", v, sizeof v)) g_hostAddress = v;
    LOG("ffmod loaded: name=%s host=%s auto=%s", g_name.c_str(), g_hostAddress.c_str(), g_auto.c_str());

    if (!archive::Open(g_dir + L"FFArchive.saf")) LOG("could not read FFArchive.saf");

    g_origAction = (game::ActionFn)SwapSlot(game::kActionSlot, (void*)&ActionHook);
    g_origPresent = (game::PresentFn)SwapSlot(game::kPresentSlot, (void*)&PresentHook);
    g_origStageAction = (game::ActionFn)SwapSlot(game::kStageActionSlot, (void*)&StageActionHook);
    LOG("hooks in place");
    (void)self;
}

}  // namespace

void LogLine(const char* fmt, ...) {
    if (!g_log) return;
    SYSTEMTIME t;
    GetLocalTime(&t);
    fprintf(g_log, "%02d:%02d:%02d.%03d ", t.wHour, t.wMinute, t.wSecond, t.wMilliseconds);
    va_list ap;
    va_start(ap, fmt);
    vfprintf(g_log, fmt, ap);
    va_end(ap);
    fputc('\n', g_log);
    fflush(g_log);
}

BOOL WINAPI DllMain(HINSTANCE inst, DWORD reason, LPVOID) {
    if (reason == DLL_PROCESS_ATTACH) {
        DisableThreadLibraryCalls(inst);
        Init(inst);
    }
    return TRUE;
}

extern "C" __declspec(dllexport) void ffmod_ping() {}
