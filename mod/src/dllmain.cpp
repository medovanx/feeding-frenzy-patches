// ffmod.dll: online play for Feeding Frenzy.
//
// FeedingFrenzy.exe (patched by tools/patch.py) loads this DLL before it starts. The DLL
// hooks four virtual functions by replacing their vtable slots (and wraps the window's
// procedure to catch the keys while a name is typed):
//   PlayerFish::setAnimPath     - in a room, your fish's art is loaded in your fish colour
//   App::onAction(std::string)  - menu buttons; adds the "online*" actions (rooms, lobby)
//                                 and starts everyone in a room together
//   StageScreen::onAction       - Continue on a stage start screen starts everyone waiting there
//   DDrawDisplay::present()     - every frame; runs the room and draws the other players'
//                                 fish and the standings over the picture just before it is shown
#include <windows.h>

#include <algorithm>
#include <cmath>
#include <cstdarg>
#include <cstdio>
#include <map>
#include <string>
#include <vector>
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
bool g_runningRemote = false;   // an action the other side asked for is being run
DWORD g_firstFrame = 0;
DWORD g_lastSend = 0;
std::string g_toast;
DWORD g_toastUntil = 0;

// Menu actions the host's game sends to everyone else's (they wait for them).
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

// ---- name and fish colour -----------------------------------------------------------

// Fish colours, as on the Online screen (tools/online.py COLORS): 0 is the fish as the
// game draws it, the others tint it. Saved in ffmod.ini, [online] color=.
const COLORREF kColors[net::kColors] = {0,
                                        RGB(235, 64, 52), RGB(255, 150, 40), RGB(250, 222, 60), RGB(90, 210, 80),
                                        RGB(40, 205, 200), RGB(60, 125, 255), RGB(165, 95, 240), RGB(255, 110, 190)};
const char* const kColorNames[net::kColors] = {"As drawn", "Red", "Orange", "Yellow", "Green", "Teal", "Blue", "Purple", "Pink"};
int g_color = 0;
std::string g_ini;   // ffmod.ini, ANSI path

constexpr COLORREF kGold = RGB(255, 236, 140), kWhite = RGB(255, 255, 255), kGreen = RGB(190, 255, 190);

// A player's name is written in their fish colour (lightened to stay readable).
COLORREF NameColor(int color) {
    if (color <= 0 || color >= net::kColors) return kGold;
    COLORREF c = kColors[color];
    auto up = [](int v) { return (BYTE)(v + (255 - v) * 45 / 100); };
    return RGB(up(GetRValue(c)), up(GetGValue(c)), up(GetBValue(c)));
}

// Typing a name: a click on the name box starts it; Enter, or any button, keeps it; Esc
// drops it. The game's window procedure is wrapped to catch the keys meanwhile.
bool g_editing = false;
std::string g_draft;
WNDPROC g_origWndProc = nullptr;
constexpr size_t kNameMax = 16;

void FinishEditing(bool keep) {
    if (!g_editing) return;
    g_editing = false;
    std::string n = g_draft;
    while (!n.empty() && n.back() == ' ') n.pop_back();
    while (!n.empty() && n.front() == ' ') n.erase(0, 1);
    if (keep && !n.empty() && n != g_name) {
        g_name = n;
        WritePrivateProfileStringA("online", "name", n.c_str(), g_ini.c_str());
        LOG("name: %s", n.c_str());
    }
}

void TypeChar(unsigned c) {
    if (c == 8) {
        if (!g_draft.empty()) g_draft.pop_back();
    } else if (c == 13) {
        FinishEditing(true);
    } else if (c == 27) {
        FinishEditing(false);
    } else if (c >= 32 && c < 127 && c != '|' && g_draft.size() < kNameMax && !(c == ' ' && g_draft.empty())) {
        g_draft += (char)c;
    }
}

LRESULT CALLBACK KeyProc(HWND w, UINT m, WPARAM wp, LPARAM lp) {
    if (g_editing) {
        if (m == WM_CHAR) {
            TypeChar((unsigned)wp);
            return 0;
        }
        if (m == WM_KEYDOWN || m == WM_KEYUP) return 0;   // the game does not see keys meant for the name
    }
    return CallWindowProc(g_origWndProc, w, m, wp, lp);
}

void WrapWindow() {
    if (g_origWndProc) return;
    HWND found = nullptr;
    EnumThreadWindows(
        GetCurrentThreadId(),
        [](HWND w, LPARAM p) -> BOOL {
            if (!GetParent(w) && IsWindowVisible(w)) {
                *(HWND*)p = w;
                return FALSE;
            }
            return TRUE;
        },
        (LPARAM)&found);
    if (!found) return;
    bool wide = IsWindowUnicode(found) != 0;
    g_origWndProc = (WNDPROC)(wide ? SetWindowLongPtrW(found, GWLP_WNDPROC, (LONG_PTR)&KeyProc)
                                   : SetWindowLongPtrA(found, GWLP_WNDPROC, (LONG_PTR)&KeyProc));
    LOG("keyboard: window wrapped");
}

void SetColor(int c) {
    if (c < 0 || c >= net::kColors) return;
    g_color = c;
    WritePrivateProfileStringA("online", "color", std::to_string(c).c_str(), g_ini.c_str());
    LOG("color: %d (%s)", c, kColorNames[c]);
}

// ---- saved race -------------------------------------------------------------------

// Each player's game keeps where they got to in their last online race (ffmod.ini,
// [race]): the stage and the score keeper as that stage began. The host's Saved Race
// starts everyone at the host's saved stage, each with their own saved score and lives.

struct SavedRace {
    bool ok = false;
    int mode = 0, stage = 0;
    int keeper[game::kKeeperInts] = {};
    std::string stageName;
};
SavedRace g_save;

SavedRace LoadSave() {
    SavedRace s;
    char v[128];
    auto num = [&](const char* key, int def) { return (int)GetPrivateProfileIntA("race", key, def, g_ini.c_str()); };
    s.stage = num("stage", -1);
    s.mode = num("mode", 0);
    const char* keys[game::kKeeperInts] = {"lives", "score", "keeper2", "keeper3", "keeper4"};
    for (int i = 0; i < game::kKeeperInts; i++) s.keeper[i] = num(keys[i], 0);
    GetPrivateProfileStringA("race", "stageName", "", v, sizeof v, g_ini.c_str());
    s.stageName = v;
    s.ok = s.stage >= 0 && (s.mode == 0 || s.mode == 1) && s.keeper[0] > 0;
    return s;
}

void WriteSave(const SavedRace& s) {
    auto put = [&](const char* key, int v) { WritePrivateProfileStringA("race", key, std::to_string(v).c_str(), g_ini.c_str()); };
    put("stage", s.stage);
    put("mode", s.mode);
    const char* keys[game::kKeeperInts] = {"lives", "score", "keeper2", "keeper3", "keeper4"};
    for (int i = 0; i < game::kKeeperInts; i++) put(keys[i], s.keeper[i]);
    WritePrivateProfileStringA("race", "stageName", s.stageName.c_str(), g_ini.c_str());
    g_save = s;
    g_save.ok = true;
}

// ---- online screens -----------------------------------------------------------------

// The pop-ups, made by tools/online.py. Only one is shown at a time.
enum Screen { kNoScreen, kOnline, kRooms, kLobbyHost, kLobbyHostSaved, kLobbyGuest, kLobbyReady, kScreenCount };
const char* const kScreenFiles[kScreenCount] = {
    nullptr, "config\\onlineScreen.xml", "config\\onlineRooms.xml", "config\\onlineLobbyHost.xml",
    "config\\onlineLobbyHostSaved.xml", "config\\onlineLobbyGuest.xml", "config\\onlineLobbyReady.xml"};
bool IsHostLobby(int s) { return s == kLobbyHost || s == kLobbyHostSaved; }
void* g_screens[kScreenCount] = {};
Screen g_shown = kNoScreen;
std::vector<net::Room> g_roomsShown;   // the rows on the rooms screen, as last drawn
bool g_ready = false;

// Pop-up geometry, as in tools/online.py (the pop-up sits at 92 + 107, 50).
constexpr int kPopX = 199, kPopY = 50, kPopW = 457;
constexpr int kRowX = 38, kRowY = 78, kRowW = 380, kRowStep = 44, kRows = 5;

void HideScreen() {
    FinishEditing(true);
    if (g_shown != kNoScreen && g_screens[g_shown]) game::HideScreen(game::App(), g_screens[g_shown], 0.1f);
    g_shown = kNoScreen;
}

void ShowScreen(Screen s) {
    if (g_shown == s) return;
    if (!g_screens[s]) g_screens[s] = game::LoadScreen(kScreenFiles[s]);
    if (!g_screens[s]) {
        LOG("could not load %s", kScreenFiles[s]);
        return;
    }
    HideScreen();
    game::ShowScreen(game::App(), g_screens[s], 0.2f);
    g_shown = s;
    LOG("screen: %s", kScreenFiles[s]);
}

void ShowOnlineHome() {
    switch (net::GetRole()) {
    case net::Role::Host: ShowScreen(g_save.ok ? kLobbyHostSaved : kLobbyHost); break;
    case net::Role::Guest: ShowScreen(g_ready ? kLobbyReady : kLobbyGuest); break;
    case net::Role::Browsing: ShowScreen(kRooms); break;
    default: ShowScreen(kOnline);
    }
}

// Returns true when the action was handled here and must not reach the game.
bool OnAction(const std::string& a) {
    if (a == "onlineName") {
        if (g_editing) {
            FinishEditing(true);
        } else {
            g_editing = true;
            g_draft = g_name;
        }
        return true;
    }
    FinishEditing(true);   // any other button keeps the name being typed
    if (a.rfind("onlineColor", 0) == 0) {
        SetColor(atoi(a.c_str() + 11));
        return true;
    }
    if (a == "online") {
        ShowOnlineHome();
        return true;
    }
    if (a == "onlineHost") {
        net::HostStart(g_name, g_color);
        ShowOnlineHome();
        return true;
    }
    if (a == "onlineJoin") {
        net::BrowseStart(g_name, g_color, g_hostAddress);
        g_roomsShown.clear();
        ShowScreen(kRooms);
        return true;
    }
    if (a.rfind("onlineRoom", 0) == 0) {
        size_t i = (size_t)atoi(a.c_str() + 10);
        if (i < g_roomsShown.size()) {
            LOG("joining %s at %s", g_roomsShown[i].name.c_str(), g_roomsShown[i].address.c_str());
            g_ready = false;
            net::JoinRoom(g_roomsShown[i]);
            ShowScreen(kLobbyGuest);
        }
        return true;
    }
    if (a == "onlineReady") {
        net::SetReady();
        g_ready = true;
        ShowScreen(kLobbyReady);
        return true;
    }
    if (a == "onlineGoNew" || a == "onlineGoTime") {
        HideScreen();
        RunAction(a == "onlineGoNew" ? "newGame" : "timeGame");
        return true;
    }
    if (a == "onlineGoSaved") {
        if (g_save.ok) RunAction("resume|" + std::to_string(g_save.mode) + "|" + std::to_string(g_save.stage));
        return true;
    }
    if (a == "onlineLeave") {
        net::Stop();
        g_ready = false;
        ShowScreen(kOnline);
        return true;
    }
    if (a == "onlineBack") {
        HideScreen();
        return true;
    }
    if (net::Connected() && IsShared(a) && !g_runningRemote) {
        if (net::GetRole() == net::Role::Guest) {
            Toast(net::HostName() + " (the host) starts the race");
            return true;
        }
        net::SetRacing(true);
        net::SendAction(a);
    }
    if (IsShared(a)) HideScreen();
    return false;
}

void __fastcall ActionHook(void* self, void* /*edx*/, game::Str action) {
    std::string a = action.c_str();
    LOG("action: %s%s", a.c_str(), g_runningRemote ? " (from another player)" : "");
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
// starts everyone's who is waiting on the same stage's start screen. Nothing else on the
// stage screens is shared, so no game is ever pulled out of a stage it is playing.
void __fastcall StageActionHook(void* self, void* /*edx*/, game::Str action) {
    std::string a = action.c_str();
    LOG("stage action: %s%s", a.c_str(), g_runningRemote ? " (from another player)" : "");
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

// The host's Saved Race: everyone starts the host's saved stage, with their own saved
// score and lives when they have a saved race in the same mode (a fresh start otherwise).
void Resume(int mode, int stage) {
    if (net::GetRole() == net::Role::Host && !g_runningRemote) {
        net::SetRacing(true);
        net::SendAction("resume|" + std::to_string(mode) + "|" + std::to_string(stage));
    }
    if (g_runningRemote && g_playing) {
        LOG("not resuming: a stage is being played here");
        return;
    }
    HideScreen();
    game::StartGame(game::App(), mode, stage);
    int* k = game::Keeper();
    if (k && g_save.ok && g_save.mode == mode) memcpy(k, g_save.keeper, sizeof g_save.keeper);
    LOG("resumed race: mode %d, stage %d, score %d, lives %d", mode, stage, k ? k[1] : 0, k ? k[0] : 0);
}

// A Continue from another player that arrived while this game was still loading.
std::string g_followStage;
DWORD g_followSince = 0;

void FollowLate() {
    if (g_followStage.empty()) return;
    static DWORD seen = 0;
    DWORD now = GetTickCount();
    if (g_playing || now - g_followSince > 30000) {
        g_followStage.clear();
        return;
    }
    if (CurrentStageName() != g_followStage) {
        seen = 0;
        return;
    }
    if (!seen) seen = now;
    if (now - seen < 700) return;   // let the start screen finish appearing
    LOG("following into %s after loading", g_followStage.c_str());
    g_followStage.clear();
    seen = 0;
    g_runningRemote = true;
    RunStageAction("stageStart");
    g_runningRemote = false;
}

void RunAction(const std::string& action) {
    if (action.rfind("resume|", 0) == 0) {
        int mode = 0, stage = 0;
        if (sscanf_s(action.c_str() + 7, "%d|%d", &mode, &stage) == 2 && (mode == 0 || mode == 1) && stage >= 0 && stage < 100)
            Resume(mode, stage);
        return;
    }
    if (action.rfind("stageStart|", 0) == 0) {
        // Another player continued into a stage: follow only from that stage's start screen.
        std::string stage = action.substr(11);
        if (!g_playing && CurrentStageName() == stage) RunStageAction("stageStart");
        else if (!g_playing && CurrentStageName().empty()) {
            // Still loading (a slow PC): follow once this stage's start screen is up.
            g_followStage = stage;
            g_followSince = GetTickCount();
            LOG("will follow into %s once it has loaded", stage.c_str());
        } else LOG("not following into %s (here: %s, %s)", stage.c_str(), CurrentStageName().c_str(), g_playing ? "playing" : "not playing");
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
void DrawGameText(HDC dc, const char* font, int x, int y, const std::string& s, COLORREF tint, int align, BYTE alpha = 255) {
    const sprites::Font* f = sprites::LoadFont(font);
    if (!f) return;
    int w = sprites::TextWidth(f, s);
    if (align == 1) x -= w / 2;
    if (align == 2) x -= w;
    sprites::DrawString(dc, f, x, y, s, tint, alpha);
}

// How one other player's fish is being drawn: where it was last drawn, and when it last
// turned or ate (to play those animations).
struct Ghost {
    float lastSx = 0;
    int lastScore = 0;
    DWORD turnAt = 0, eatAt = 0;
    float dx = 0, dy = 0;
    bool placed = false, logged = false;
    DWORD lastLog = 0;
};
std::map<int, Ghost> g_ghosts;

void DrawGhost(HDC dc, const net::RemoteFish& rf) {
    const net::FishState& r = rf.state;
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
    // animation when that player's score goes up; swim otherwise.
    Ghost& g = g_ghosts[rf.id];
    DWORD now = GetTickCount();
    if (g.lastSx != 0 && (g.lastSx < 0) != (r.sx < 0)) g.turnAt = now;
    if (r.score > g.lastScore && g.placed) g.eatAt = now;
    g.lastSx = r.sx;
    g.lastScore = r.score;
    const std::vector<sprites::Frame>* set = swim;
    DWORD started = 0;
    if (eat && !eat->empty() && now - g.eatAt < eat->size() * 33) {
        set = eat;
        started = g.eatAt;
    } else if (turn && !turn->empty() && now - g.turnAt < turn->size() * 33) {
        set = turn;
        started = g.turnAt;
    }
    size_t idx = started ? ((now - started) / 33) % set->size() : ((now + rf.id * 170) / 33) % set->size();
    const sprites::Frame& fr = rf.color > 0 && rf.color < net::kColors ? sprites::Tinted((*set)[idx], kColors[rf.color]) : (*set)[idx];
    float s =fabsf(r.sy) > 0.01f ? fabsf(r.sy) : 0.4f;
    int w = (int)(fr.w * s), h = (int)(fr.h * s);
    // Ease towards the last position received (updates come 20 times a second).
    if (!g.placed || fabsf(r.x - g.dx) > 150 || fabsf(r.y - g.dy) > 150) {
        g.dx = r.x;
        g.dy = r.y;
        g.placed = true;
    } else {
        g.dx += (r.x - g.dx) * 0.35f;
        g.dy += (r.y - g.dy) * 0.35f;
    }
    int cx = (int)(g.dx + ox), cy = (int)(g.dy + oy);
    HDC mem = CreateCompatibleDC(dc);
    HGDIOBJ old = SelectObject(mem, r.sx < 0 ? fr.mirrored : fr.bmp);
    BLENDFUNCTION bf{AC_SRC_OVER, 0, 170, AC_SRC_ALPHA};
    AlphaBlend(dc, cx - w / 2, cy - h / 2, w, h, mem, 0, 0, fr.w, fr.h, bf);
    SelectObject(mem, old);
    DeleteDC(mem);
    DrawGameText(dc, kInfoFont, cx, cy - h / 2 - 20, rf.name, NameColor(rf.color), 1);
    if (!g.logged) {
        LOG("drawing %s's fish (%s at %.0f,%.0f, colour %d)", rf.name.c_str(), r.stage, r.x, r.y, rf.color);
        g.logged = true;
    }
    if (now - g.lastLog > 2000) {
        LOG("fish of %s at %.0f,%.0f", rf.name.c_str(), r.x, r.y);
        g.lastLog = now;
    }
}

std::string ShortStage(const std::string& st) {
    size_t colon = st.find(':');
    return colon == std::string::npos ? st : st.substr(0, colon);   // "Stage 3"
}

// The race standings at the top right, under the HUD: everyone's score, best first.
void DrawStandings(HDC dc, const std::vector<net::RemoteFish>& others) {
    struct Line {
        std::string name, stage;
        int score;
        bool me;
        int color;
    };
    std::vector<Line> lines;
    std::string here = CurrentStageName();
    lines.push_back({g_name, "", game::Score(), true, g_color});
    for (auto& o : others)
        if (o.ageMs < 5000)
            lines.push_back({o.name, o.state.stage[0] && here != o.state.stage ? ShortStage(o.state.stage) : "", o.state.score, false, o.color});
    if (lines.size() < 2) return;
    std::stable_sort(lines.begin(), lines.end(), [](const Line& a, const Line& b) { return a.score > b.score; });
    int y = 80;
    for (size_t i = 0; i < lines.size(); i++, y += 22) {
        const Line& l = lines[i];
        std::string text = std::to_string(i + 1) + ". " + l.name + (l.stage.empty() ? "" : " (" + l.stage + ")") + ": " + FormatScore(l.score);
        DrawGameText(dc, kHudFont, 842, y, text, l.me && !l.color ? kWhite : NameColor(l.color), 2);
    }
}

void DrawRooms(HDC dc) {
    g_roomsShown = net::Rooms();
    if (g_roomsShown.size() > (size_t)kRows) g_roomsShown.resize(kRows);
    static size_t lastCount = (size_t)-1;
    if (g_roomsShown.size() != lastCount) {
        LOG("rooms listed: %u", (unsigned)g_roomsShown.size());
        lastCount = g_roomsShown.size();
    }
    if (g_roomsShown.empty()) {
        DrawGameText(dc, kInfoFont, kPopX + kPopW / 2, kPopY + kRowY + 2 * kRowStep + 10, net::Status(), kWhite, 1);
        return;
    }
    for (size_t i = 0; i < g_roomsShown.size(); i++) {
        const net::Room& r = g_roomsShown[i];
        int x = kPopX + kRowX, y = kPopY + kRowY + (int)i * kRowStep;
        DrawGameText(dc, kHudFont, x + 14, y + 7, r.name, kWhite, 0);
        bool full = r.players >= r.max;
        char right[64];
        sprintf_s(right, "%s%d / %d players", r.racing ? "racing, " : "", r.players, r.max);
        DrawGameText(dc, kInfoFont, x + kRowW - 14, y + 10, full ? "full" : right, full ? RGB(255, 170, 150) : kGold, 2);
    }
}

void DrawLobby(HDC dc) {
    auto roster = net::Roster();
    int cx = kPopX + kPopW / 2;
    if (!net::Connected()) {
        DrawGameText(dc, kInfoFont, cx, kPopY + 140, net::Status(), kWhite, 1);
        return;
    }
    std::string room = roster.empty() ? "" : roster[0].name + "'s room";
    char sub[96];
    sprintf_s(sub, "%s  -  %d of %d players", room.c_str(), (int)roster.size(), net::kMaxPlayers);
    DrawGameText(dc, kInfoFont, cx, kPopY + 44, sub, kWhite, 1);
    int me = net::MyId();
    for (int i = 0; i < net::kMaxPlayers; i++) {
        int y = kPopY + 74 + i * 30, x = kPopX + 70;
        if (i >= (int)roster.size()) {
            DrawGameText(dc, kHudFont, x, y, "Open", kWhite, 0, 90);
            continue;
        }
        const net::Player& p = roster[i];
        DrawGameText(dc, kHudFont, x, y, p.name + (p.id == me ? " (you)" : ""), p.id == me && !p.color ? kWhite : NameColor(p.color), 0);
        const char* tag = p.id == 0 ? "Host" : p.ready ? "Ready" : "Not ready";
        DrawGameText(dc, kInfoFont, kPopX + kPopW - 70, y + 3, tag, p.id == 0 ? kGold : p.ready ? kGreen : RGB(200, 200, 200), 2);
    }
    int ready = 0;
    for (auto& p : roster) ready += p.id != 0 && p.ready;
    if (g_shown == kLobbyGuest)
        DrawGameText(dc, kInfoFont, cx, kPopY + 240, "Click Ok when you're ready. " + net::HostName() + " starts the race.", kWhite, 1);
    if (g_shown == kLobbyReady)
        DrawGameText(dc, kInfoFont, cx, kPopY + 240, "You're ready. Waiting for " + net::HostName() + " to start the race...", kGreen, 1);
    std::string saved = g_save.ok ? ShortStage(g_save.stageName) + (g_save.mode == 1 ? " (Time Attack)" : "") + ", " +
                                        FormatScore(g_save.keeper[1]) + " points"
                                  : "";
    if ((g_shown == kLobbyGuest || g_shown == kLobbyReady) && g_save.ok)
        DrawGameText(dc, kInfoFont, cx, kPopY + 266, "Your saved race: " + saved, kGold, 1);
    if (g_shown == kLobbyHostSaved) DrawGameText(dc, kInfoFont, kPopX + 228, kPopY + 302, saved, kGold, 1);
    if (IsHostLobby(g_shown) && roster.size() > 1) {
        char line[64];
        sprintf_s(line, "%d of %d ready", ready, (int)roster.size() - 1);
        DrawGameText(dc, kInfoFont, kPopX + 60, kPopY + 342, line, ready == (int)roster.size() - 1 ? kGreen : kWhite, 0);
    }
}

// The Online screen's name box (with a caret while typing) and the chosen fish colour.
// Positions as in tools/online.py (NAME_*, SWATCH*).
constexpr int kNameX = 128, kNameY = 216, kNameW = 270, kNameH = 36;
constexpr int kSwatch = 34, kSwatchStep = 40, kSwatchY = 262, kSwatchX = 51;

void DrawNameAndColor(HDC dc) {
    const sprites::Font* f = sprites::LoadFont(kHudFont);
    int x = kPopX + kNameX + 14, y = kPopY + kNameY + (kNameH - (f ? f->height : 16)) / 2;
    std::string shown = g_editing ? g_draft : g_name;
    DrawGameText(dc, kHudFont, x, y, shown, NameColor(g_color), 0);
    if (g_editing) {
        if ((GetTickCount() / 500) % 2 == 0) {
            int cx = x + (f ? sprites::TextWidth(f, shown) : 0) + 2;
            RECT caret{cx, kPopY + kNameY + 8, cx + 2, kPopY + kNameY + kNameH - 8};
            FillRect(dc, &caret, (HBRUSH)GetStockObject(WHITE_BRUSH));
        }
    } else {
        const sprites::Font* info = sprites::LoadFont(kInfoFont);
        int hintLeft = kPopX + kNameX + kNameW - 12 - (info ? sprites::TextWidth(info, "click to change") : 0);
        if (f && x + sprites::TextWidth(f, shown) < hintLeft - 12)
            DrawGameText(dc, kInfoFont, kPopX + kNameX + kNameW - 12, kPopY + kNameY + 11, "click to change", kWhite, 2, 110);
    }
    // A white ring around the chosen colour, and its name underneath.
    int sx = kPopX + kSwatchX + g_color * kSwatchStep, sy = kPopY + kSwatchY;
    HPEN pen = CreatePen(PS_SOLID, 2, RGB(255, 255, 255));
    HGDIOBJ oldPen = SelectObject(dc, pen), oldBrush = SelectObject(dc, GetStockObject(NULL_BRUSH));
    Ellipse(dc, sx - 3, sy - 3, sx + kSwatch + 3, sy + kSwatch + 3);
    SelectObject(dc, oldPen);
    SelectObject(dc, oldBrush);
    DeleteObject(pen);
    std::string label = std::string("Fish colour: ") + kColorNames[g_color];
    DrawGameText(dc, kInfoFont, kPopX + kPopW / 2, kPopY + kSwatchY + kSwatch + 6, label, NameColor(g_color), 1);
}

void DrawOverlay(void* display) {
    void* surf = game::Field<void*>(display, game::kBackSurface);
    if (!surf) return;
    using GetDCFn = HRESULT(__stdcall*)(void*, HDC*);
    using ReleaseDCFn = HRESULT(__stdcall*)(void*, HDC);
    void** vt = *(void***)surf;
    HDC dc = nullptr;
    if (FAILED(((GetDCFn)vt[0x44 / 4])(surf, &dc)) || !dc) return;

    switch (g_shown) {
    case kOnline: {
        std::string st = net::Status();
        if (st != "Not connected") DrawGameText(dc, kInfoFont, 427, 458, st, RGB(255, 225, 170), 1);
        DrawNameAndColor(dc);
        break;
    }
    case kRooms: DrawRooms(dc); break;
    case kLobbyHost:
    case kLobbyHostSaved:
    case kLobbyGuest:
    case kLobbyReady: DrawLobby(dc); break;
    default:
        if (net::GetRole() == net::Role::Host || net::GetRole() == net::Role::Guest) {
            size_t n = net::Roster().size();
            std::string line = net::Connected()
                                   ? "Online: " + std::to_string(n) + (n == 1 ? " player" : " players") + " in " + net::HostName() + "'s room"
                                   : net::Status();
            DrawGameText(dc, kInfoFont, 427, 458, line, net::Connected() ? kGreen : RGB(255, 225, 170), 1);
        }
    }

    void* stage = game::Stage();
    if (stage && net::Connected()) {
        auto others = net::Remotes();
        std::string here = CurrentStageName();
        for (auto& o : others)
            if (o.ageMs < 2000 && o.state.alive && here == o.state.stage) DrawGhost(dc, o);
        DrawStandings(dc, others);
    }
    if (GetTickCount() < g_toastUntil) DrawGameText(dc, kHudFont, 427, 226, g_toast, kGold, 1);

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
    // The score keeper as the stage begins (kept while its start screen is up).
    static SavedRace atStart;
    int* k = game::Keeper();
    if (!playing && k) {
        memcpy(atStart.keeper, k, sizeof atStart.keeper);
        atStart.mode = *(int*)((char*)k + game::kKeeperMode);
        atStart.stage = game::Field<int>(game::App(), game::kAppStageIndex);
    }
    if (!playing && (fabsf(x - lx) > 0.5f || fabsf(y - ly) > 0.5f) && lx != 0) {
        playing = true;
        const game::Str& name = *(game::Str*)((char*)game::Stage() + game::kStageName);
        LOG("playing: %s", name.c_str());
        // In an online race, remember this stage so the next room can carry on from it.
        if (net::Connected() && k && atStart.keeper[0] > 0) {
            atStart.stageName = name.c_str();
            WriteSave(atStart);
            LOG("saved race: mode %d, stage %d (%s), score %d, lives %d", atStart.mode, atStart.stage, name.c_str(),
                atStart.keeper[1], atStart.keeper[0]);
        }
    }
    static DWORD since = 0;
    if (!playing) since = 0;
    else if (!since) since = GetTickCount();
    else if (since != 1 && GetTickCount() - since > 4000) {
        auto others = net::Remotes();
        if (!others.empty() && others.size() + 1 >= net::Roster().size()) {
            std::string line;
            for (auto& o : others) line += ", " + o.name + " " + std::to_string(o.state.score);
            LOG("scores: mine %d%s (%u players)", game::Score(), line.c_str(), (unsigned)(others.size() + 1));
            since = 1;
        }
    }
    lx = x;
    ly = y;
}

// The room changed: someone joined or left, or the host closed it.
void WatchRoom() {
    std::string e;
    while (net::PopEvent(e))
        if (g_shown == kNoScreen) Toast(e);   // a lobby shows its players already
    bool inRoom = net::GetRole() == net::Role::Host || net::GetRole() == net::Role::Guest;
    if ((g_shown == kLobbyGuest || g_shown == kLobbyReady) && !inRoom) {
        g_ready = false;
        ShowScreen(kOnline);
    }
    // Back in the lobby: the race is over and the room shows as open again.
    if (IsHostLobby(g_shown)) net::SetRacing(false);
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

int g_autoPlayers = 2;   // FFMOD_PLAYERS: the host starts the race when this many are in and ready
std::string g_autoStart = "onlineGoNew";   // FFMOD_START: which Go the host clicks

void AutoPilot() {
    // FFMOD_AUTO=host|join: used by tools/test_online.py to play every side on one PC.
    if (g_auto == "tour" || g_auto == "timetour" || g_auto == "play") {
        Tour();
        return;
    }
    DWORD t = GetTickCount() - g_firstFrame;
    static int step = 0;
    static DWORD at = 0;
    if (g_auto == "name") {
        // FFMOD_AUTO=name: open Online, click the name box, type FFMOD_TYPE (as key presses
        // to the game's window), press Enter, pick colour FFMOD_PICK (tools/test_name.py).
        static std::string typing;
        HWND w = FindWindowA(nullptr, "Feeding Frenzy");
        if (step == 0 && t > 4000) {
            RunAction("online");
            step = 1;
        } else if (step == 1 && t > 5000) {
            RunAction("onlineName");
            char v[64] = "";
            GetEnvironmentVariableA("FFMOD_TYPE", v, sizeof v);
            typing = std::string(32, '\b') + v + "\r";   // clear the old name first
            step = 2;
        } else if (step == 2 && t > 6000) {
            for (char c : typing) PostMessageA(w, WM_CHAR, (WPARAM)(unsigned char)c, 0);
            at = GetTickCount();
            step = 3;
        } else if (step == 3 && GetTickCount() - at > 1000) {
            char v[16] = "0";
            GetEnvironmentVariableA("FFMOD_PICK", v, sizeof v);
            RunAction(std::string("onlineColor") + v);
            LOG("auto: name and colour set");
            step = 4;
        }
        return;
    }
    if (step == 0 && t > 4000) {
        RunAction("online");
        step = 1;
    } else if (step == 1 && t > 5000) {
        RunAction(g_auto == "host" ? "onlineHost" : "onlineJoin");
        step = 2;
    } else if (step == 2 && g_auto == "host") {
        auto roster = net::Roster();
        int ready = 0;
        for (auto& p : roster) ready += p.ready;
        if ((int)roster.size() >= g_autoPlayers && ready == (int)roster.size()) {
            LOG("auto: everyone is ready (%d players)", (int)roster.size());
            at = GetTickCount();
            step = 3;
        }
    } else if (step == 3 && GetTickCount() - at > 2500) {
        RunAction(g_autoStart);
        at = GetTickCount();
        step = 4;
    } else if (step == 4 && GetTickCount() - at > 5000) {
        RunAction("stageStart");
        step = 5;
    } else if (step == 2 && g_auto == "join" && g_shown == kRooms && !g_roomsShown.empty()) {
        at = GetTickCount();
        step = 6;
    } else if (step == 6 && GetTickCount() - at > 1500) {
        RunAction("onlineRoom0");
        at = GetTickCount();
        step = 7;
    } else if (step == 7 && net::Connected() && GetTickCount() - at > 1500) {
        RunAction("onlineReady");
        step = 8;
    }
}

void __fastcall PresentHook(void* display, void* /*edx*/) {
    if (!g_firstFrame) g_firstFrame = GetTickCount();
    WrapWindow();
    std::string a;
    while (net::PopAction(a)) {
        g_runningRemote = true;
        RunAction(a);
        g_runningRemote = false;
    }
    FollowLate();
    if (!g_auto.empty()) AutoPilot();
    if (net::Connected()) SendMyState();
    WatchStage();
    WatchRoom();
    DrawOverlay(display);
    g_origPresent(display);
}

// ---- your own fish's colour -----------------------------------------------------------

// The game can recolour a player fish itself: an hsvOffset in its config makes a colour
// filter (0x448960) that the fish is given (virtual +0x1f0) before it loads its art
// (+0xe8, the animPath), and the filter's first virtual function recolours each pixel as
// the art loads. In an online room the player's fish is given such a filter with our own
// pixel function, which tints it the way the other players' games tint its ghost.
using SetAnimPathFn = void(__thiscall*)(void* fish, game::Str path);
using SetFilterFn = void(__thiscall*)(void* fish, void* filter);
using FilterCtorFn = void*(__thiscall*)(void* self, int mostDerived);
SetAnimPathFn g_origSetAnimPath = nullptr;

void __fastcall TintPixel(void* /*self*/, void* /*edx*/, int /*x*/, int /*y*/, uint32_t r, uint32_t g, uint32_t b, uint32_t a,
                          uint8_t* outR, uint8_t* outG, uint8_t* outB, uint8_t* outA) {
    uint8_t cr = (uint8_t)r, cg = (uint8_t)g, cb = (uint8_t)b;
    if (g_color > 0 && g_color < net::kColors) sprites::Colorize(cr, cg, cb, kColors[g_color]);
    *outR = cr;
    *outG = cg;
    *outB = cb;
    *outA = (uint8_t)a;
}
void* g_tintFilterVtable[1] = {(void*)&TintPixel};

void __fastcall SetAnimPathHook(void* fish, void* /*edx*/, game::Str path) {
    if (g_color > 0 && net::Connected()) {
        void* filter = game::Alloc(game::kFilterSize);
        if (filter) {
            ((FilterCtorFn)game::kFilterCtor)(filter, 1);
            *(void**)filter = g_tintFilterVtable;
            ((SetFilterFn)(*(void***)fish)[game::kSetFilterSlot / 4])(fish, filter);
            LOG("your fish: %s", kColorNames[g_color]);
        }
    }
    g_origSetAnimPath(fish, path);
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
    g_ini = ini;
    g_save = LoadSave();
    char buf[256];
    DWORD nameLen = sizeof buf;
    if (!GetUserNameA(buf, &nameLen)) strcpy_s(buf, "Player");
    char v[256];
    GetPrivateProfileStringA("online", "name", buf, v, sizeof v, ini);
    g_name = v;
    g_color = (int)GetPrivateProfileIntA("online", "color", 0, ini);
    if (g_color < 0 || g_color >= net::kColors) g_color = 0;
    GetPrivateProfileStringA("online", "host", "", v, sizeof v, ini);
    g_hostAddress = v;
    if (GetEnvironmentVariableA("FFMOD_AUTO", v, sizeof v)) g_auto = v;
    if (GetEnvironmentVariableA("FFMOD_NAME", v, sizeof v)) g_name = v;
    if (GetEnvironmentVariableA("FFMOD_HOST", v, sizeof v)) g_hostAddress = v;
    if (GetEnvironmentVariableA("FFMOD_COLOR", v, sizeof v)) g_color = atoi(v) % net::kColors;
    if (GetEnvironmentVariableA("FFMOD_PLAYERS", v, sizeof v)) g_autoPlayers = atoi(v);
    if (GetEnvironmentVariableA("FFMOD_START", v, sizeof v)) g_autoStart = v;
    LOG("ffmod loaded: name=%s color=%d host=%s auto=%s", g_name.c_str(), g_color, g_hostAddress.c_str(), g_auto.c_str());
    if (g_save.ok) LOG("saved race: mode %d, stage %d (%s), score %d, lives %d", g_save.mode, g_save.stage, g_save.stageName.c_str(), g_save.keeper[1], g_save.keeper[0]);

    if (!archive::Open(g_dir + L"FFArchive.saf")) LOG("could not read FFArchive.saf");

    g_origAction = (game::ActionFn)SwapSlot(game::kActionSlot, (void*)&ActionHook);
    g_origPresent = (game::PresentFn)SwapSlot(game::kPresentSlot, (void*)&PresentHook);
    g_origStageAction = (game::ActionFn)SwapSlot(game::kStageActionSlot, (void*)&StageActionHook);
    g_origSetAnimPath = (SetAnimPathFn)SwapSlot(game::kPlayerAnimPathSlot, (void*)&SetAnimPathHook);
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
