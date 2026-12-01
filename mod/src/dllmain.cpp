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

// Menu actions the host's game sends to the guest's (the guest waits for them).
const char* const kSharedActions[] = {"newGame", "timeGame"};
bool g_playing = false;   // the local stage is running (the fish has moved)

std::string CurrentStageName() {
    void* st = game::Stage();
    return st ? std::string(((game::Str*)((char*)st + game::kStageName))->c_str()) : std::string();
}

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

// Continue on a stage start screen: whoever clicks first starts their own stage, and
// starts the other player's too if they are waiting on the same stage's start screen.
// Nothing else on the stage screens is shared, so neither game is ever pulled out of a
// stage it is playing.
void __fastcall StageActionHook(void* self, void* /*edx*/, game::Str action) {
    std::string a = action.c_str();
    LOG("stage action: %s%s", a.c_str(), g_runningRemote ? " (from the other player)" : "");
    if (net::Connected() && a == "stageStart" && !g_runningRemote) net::SendAction("stageStart|" + CurrentStageName());
    g_origStageAction(self, action);
}

void RunStageAction(const std::string& action) {
    void* stageMgr = game::Field<void*>(game::App(), game::kAppStage);
    if (!stageMgr) return;
    alignas(8) char standIn[0x40] = {};
    *(void**)(standIn + 0x14) = stageMgr;
    StageActionHook(standIn, nullptr, game::MakeStr(action.c_str()));
}

void RunAction(const std::string& action) {
    if (action.rfind("stageStart|", 0) == 0) {
        // The other player continued into a stage: follow only from that stage's start screen.
        std::string stage = action.substr(11);
        if (!g_playing && CurrentStageName() == stage) RunStageAction("stageStart");
        else LOG("not following into %s (here: %s, %s)", stage.c_str(), CurrentStageName().c_str(), g_playing ? "playing" : "not playing");
        return;
    }
    if (IsStageAction(action)) {
        RunStageAction(action);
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

// Text in one of the game's own fonts. align: 0 left, 1 centre, 2 right.
constexpr const char* kInfoFont = "resources/menus/infoText14.xml";
constexpr const char* kHudFont = "resources/hud/textFont.xml";

void DrawGameText(HDC dc, const char* font, int x, int y, const std::string& s, COLORREF tint, int align) {
    const sprites::Font* f = sprites::LoadFont(font);
    if (!f) return;
    int w = sprites::TextWidth(f, s);
    if (align == 1) x -= w / 2;
    if (align == 2) x -= w;
    sprites::DrawString(dc, f, x, y, s, tint);
}

void DrawGhost(HDC dc, const net::FishState& r) {
    void* stage = game::Stage();
    if (!stage) return;
    std::string species = archive::SpeciesForStage(r.stage);
    const auto* swim = sprites::Anim(species, "swim");
    const auto* turn = sprites::Anim(species, "turn");
    const auto* eat = sprites::Anim(species, "eat");
    if (!swim || swim->empty()) return;
    void* layer = game::Field<void*>(stage, game::kStageLayer);
    float ox = layer ? game::Field<float>(layer, game::kPosX) : 0.f;
    float oy = layer ? game::Field<float>(layer, game::kPosY) : 0.f;

    // Play the game's turn animation when the fish changes direction, and its eat
    // animation when the other player's score goes up; swim otherwise.
    static float lastSx = 0;
    static int lastScore = 0;
    static DWORD turnAt = 0, eatAt = 0;
    DWORD now = GetTickCount();
    if (lastSx != 0 && (lastSx < 0) != (r.sx < 0)) turnAt = now;
    if (r.score > lastScore && lastScore >= 0) eatAt = now;
    lastSx = r.sx;
    lastScore = r.score;
    const std::vector<sprites::Frame>* set = swim;
    DWORD started = 0;
    if (eat && !eat->empty() && now - eatAt < eat->size() * 33) {
        set = eat;
        started = eatAt;
    } else if (turn && !turn->empty() && now - turnAt < turn->size() * 33) {
        set = turn;
        started = turnAt;
    }
    size_t idx = started ? ((now - started) / 33) % set->size() : (now / 33) % set->size();
    const auto& fr = (*set)[idx];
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
    DrawGameText(dc, kInfoFont, cx, cy - h / 2 - 20, net::PeerName(), RGB(255, 236, 140), 1);
    static bool logged = false;
    static DWORD lastLog = 0;
    if (!logged) {
        LOG("drawing the other player's fish (%s at %.0f,%.0f)", r.stage, r.x, r.y);
        logged = true;
    }
    if (now - lastLog > 2000) {
        LOG("other fish at %.0f,%.0f", r.x, r.y);
        lastLog = now;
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
        DrawGameText(dc, kInfoFont, 427, 266, net::Status(), RGB(255, 255, 255), 1);
        if (net::Connected())
            DrawGameText(dc, kInfoFont, 427, 290, "Press Back, then start New Game or Time Attack together", RGB(255, 236, 140), 1);
    } else if (net::GetRole() != net::Role::None) {
        std::string line = net::Connected() ? "Online with " + net::PeerName() : net::Status();
        DrawGameText(dc, kInfoFont, 427, 458, line, net::Connected() ? RGB(190, 255, 190) : RGB(255, 225, 170), 1);
    }

    net::FishState r;
    uint32_t age;
    void* stage = game::Stage();
    if (stage && net::Connected() && net::Remote(r, age) && age < 2000 && r.alive) {
        const game::Str& name = *(game::Str*)((char*)stage + game::kStageName);
        if (r.stage == std::string(name.c_str())) DrawGhost(dc, r);
    }
    if (stage && net::Connected() && net::Remote(r, age)) {
        char line[160];
        std::string here = CurrentStageName();
        if (r.stage[0] && here != r.stage) {
            std::string st = r.stage;
            size_t colon = st.find(':');
            if (colon != std::string::npos) st = st.substr(0, colon);   // "Stage 3"
            sprintf_s(line, "%s (%s): %s", net::PeerName().c_str(), st.c_str(), FormatScore(r.score).c_str());
        } else {
            sprintf_s(line, "%s: %s", net::PeerName().c_str(), FormatScore(r.score).c_str());
        }
        DrawGameText(dc, kHudFont, 842, 88, line, RGB(255, 236, 140), 2);
    }
    if (GetTickCount() < g_toastUntil) DrawGameText(dc, kHudFont, 427, 226, g_toast, RGB(255, 236, 140), 1);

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
    bool& playing = g_playing;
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

void Tour() {
    // FFMOD_AUTO=tour|timetour: start a stage, then pause it (tools/test_screens.py
    // takes screenshots along the way).
    DWORD t = GetTickCount() - g_firstFrame;
    static int step = 0;
    if (step == 0 && t > 4000) {
        RunAction(g_auto == "timetour" ? "timeGame" : "newGame");
        LOG("tour: stage start screen");
        step = 1;
    } else if (step == 1 && t > 9000) {
        RunAction("stageStart");
        step = 2;
    } else if (step == 2 && t > 15000) {
        LOG("tour: playing");
        step = 3;
    } else if (step == 3 && t > 18000 && g_auto != "play") {
        HWND w = FindWindowA(nullptr, "Feeding Frenzy");
        PostMessageA(w, WM_KEYDOWN, 'P', 0);
        PostMessageA(w, WM_CHAR, 'p', 0);
        PostMessageA(w, WM_KEYUP, 'P', 0);
        LOG("tour: paused");
        step = 4;
    }
}

void AutoPilot() {
    // FFMOD_AUTO=host|join: used by tools/test_online.py to play both sides on one PC.
    if (g_auto == "tour" || g_auto == "timetour" || g_auto == "play") {
        Tour();
        return;
    }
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
    } else if (reason == DLL_PROCESS_DETACH) {
        net::Shutdown();
        LOG("ffmod unloaded");
    }
    return TRUE;
}

extern "C" __declspec(dllexport) void ffmod_ping() {}
