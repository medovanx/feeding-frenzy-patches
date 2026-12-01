#include "net.h"

#include <winsock2.h>
#include <ws2tcpip.h>
#include <iphlpapi.h>

#include <algorithm>
#include <atomic>
#include <cstring>
#include <deque>
#include <map>
#include <mutex>
#include <thread>

#include "log.h"

#pragma comment(lib, "ws2_32.lib")
#pragma comment(lib, "iphlpapi.lib")

namespace net {

namespace {
constexpr uint16_t kUdpPort = 47321;
constexpr uint16_t kTcpPort = 47322;
// Version 3 adds fish colours; older games do not see these rooms (and the other way round).
constexpr char kQuery[] = "FFLAN3?";
constexpr char kMagic[] = "FFLAN3";
constexpr size_t kMaxName = 24;
enum : uint8_t { kHello = 1, kAction = 2, kState = 3, kBye = 4, kWelcome = 5, kReject = 6, kRoster = 7, kReady = 8 };

struct Remote {
    FishState s;
    DWORD t;
};

struct Client {
    SOCKET s = INVALID_SOCKET;
    int id = -1;           // -1 until it said hello and was let in
    std::string name;
    bool ready = false;
    int color = 0;
    std::string in;        // bytes received, not yet a whole message
};

struct SeenRoom {
    Room room;
    DWORD seen;
};

// Shared with the game's thread (under g_lock).
std::mutex g_lock;
std::string g_status = "Not connected";
std::string g_myName;
int g_myColor = 0;
std::string g_roomName;
std::vector<Player> g_roster;
std::deque<std::string> g_actions;
std::deque<std::string> g_events;
std::map<int, Remote> g_remotes;
std::vector<SeenRoom> g_rooms;

std::atomic<Role> g_role{Role::None};
std::atomic<bool> g_connected{false};
std::atomic<bool> g_stop{false};
std::atomic<bool> g_racing{false};
std::atomic<int> g_myId{-1};
std::thread g_thread;
std::mutex g_sendLock;

// Guest: the connection to the host.
std::atomic<SOCKET> g_sock{INVALID_SOCKET};
// Host: the players' connections. Changed by the host thread under g_clientsLock; the
// game's thread takes the lock to send to them.
std::mutex g_clientsLock;
std::vector<Client> g_clients;

void SetStatus(const std::string& s) {
    std::lock_guard<std::mutex> g(g_lock);
    if (g_status != s) LOG("net: %s", s.c_str());
    g_status = s;
}

void Event(const std::string& s) {
    LOG("net event: %s", s.c_str());
    std::lock_guard<std::mutex> g(g_lock);
    g_events.push_back(s);
}

bool WsaUp() {
    static bool up = false;
    if (!up) {
        WSADATA w;
        up = WSAStartup(MAKEWORD(2, 2), &w) == 0;
    }
    return up;
}

std::string CleanName(std::string n) {
    for (char& c : n)
        if ((unsigned char)c < 32 || c == '|') c = ' ';
    if (n.size() > kMaxName) n.resize(kMaxName);
    if (n.empty()) n = "Player";
    return n;
}

bool SendRaw(SOCKET s, uint8_t type, const void* data, uint16_t len) {
    std::lock_guard<std::mutex> g(g_sendLock);
    std::string frame(3 + len, '\0');
    uint16_t total = (uint16_t)(len + 1);
    memcpy(&frame[0], &total, 2);
    frame[2] = (char)type;
    if (len) memcpy(&frame[3], data, len);
    return send(s, frame.data(), (int)frame.size(), 0) == (int)frame.size();
}

bool SendStr(SOCKET s, uint8_t type, const std::string& body) {
    return SendRaw(s, type, body.data(), (uint16_t)body.size());
}

// Takes one whole message off the front of `in`.
bool NextFrame(std::string& in, uint8_t& type, std::string& body, bool& bad) {
    if (in.size() < 3) return false;
    uint16_t total;
    memcpy(&total, in.data(), 2);
    if (total == 0) {
        bad = true;
        return false;
    }
    if (in.size() < 2u + total) return false;
    type = (uint8_t)in[2];
    body.assign(in, 3, total - 1);
    in.erase(0, 2u + total);
    return true;
}

std::string LocalAddresses() {
    std::string out;
    ULONG size = 0;
    GetIpAddrTable(nullptr, &size, FALSE);
    std::vector<char> buf(size);
    auto* t = (MIB_IPADDRTABLE*)buf.data();
    if (size && GetIpAddrTable(t, &size, FALSE) == NO_ERROR) {
        for (DWORD i = 0; i < t->dwNumEntries; i++) {
            in_addr a;
            a.s_addr = t->table[i].dwAddr;
            if (a.s_addr == 0 || (ntohl(a.s_addr) >> 24) == 127) continue;
            char ip[32];
            inet_ntop(AF_INET, &a, ip, sizeof ip);
            if (!out.empty()) out += ", ";
            out += ip;
        }
    }
    return out;
}

// Where to ask for rooms: every network this PC is on, this PC itself, and the address
// from ffmod.ini.
std::vector<in_addr> QueryTargets(const std::string& extra) {
    std::vector<in_addr> out;
    auto add = [&](uint32_t net_order) {
        for (auto& a : out)
            if (a.s_addr == net_order) return;
        in_addr a;
        a.s_addr = net_order;
        out.push_back(a);
    };
    add(INADDR_BROADCAST);
    add(htonl(INADDR_LOOPBACK));
    ULONG size = 0;
    GetIpAddrTable(nullptr, &size, FALSE);
    std::vector<char> buf(size);
    auto* t = (MIB_IPADDRTABLE*)buf.data();
    if (size && GetIpAddrTable(t, &size, FALSE) == NO_ERROR) {
        for (DWORD i = 0; i < t->dwNumEntries; i++) {
            DWORD a = t->table[i].dwAddr, m = t->table[i].dwMask;
            if (a == 0 || (ntohl(a) >> 24) == 127 || m == 0) continue;
            add(a | ~m);
        }
    }
    if (!extra.empty()) {
        addrinfo hints{}, *res = nullptr;
        hints.ai_family = AF_INET;
        if (getaddrinfo(extra.c_str(), nullptr, &hints, &res) == 0) {
            add(((sockaddr_in*)res->ai_addr)->sin_addr.s_addr);
            freeaddrinfo(res);
        }
    }
    return out;
}

// ---- host ---------------------------------------------------------------------

std::string EncodeRoster(const std::vector<Player>& r) {
    std::string out(1, (char)r.size());
    for (auto& p : r) {
        out += (char)p.id;
        out += (char)(p.ready ? 1 : 0);
        out += (char)p.color;
        out += (char)p.name.size();
        out += p.name;
    }
    return out;
}

std::vector<Player> DecodeRoster(const std::string& b) {
    std::vector<Player> r;
    if (b.empty()) return r;
    size_t n = (uint8_t)b[0], i = 1;
    while (r.size() < n && i + 4 <= b.size()) {
        Player p;
        p.id = (uint8_t)b[i];
        p.ready = b[i + 1] != 0;
        p.color = (uint8_t)b[i + 2] % kColors;
        size_t len = (uint8_t)b[i + 3];
        i += 4;
        if (i + len > b.size()) break;
        p.name = b.substr(i, len);
        i += len;
        r.push_back(p);
    }
    return r;
}

// Host thread only (or under g_clientsLock).
void SendToClients(uint8_t type, const std::string& body, int except = -1) {
    for (auto& c : g_clients)
        if (c.id >= 0 && c.id != except) SendStr(c.s, type, body);
}

void PublishRoster() {
    std::vector<Player> r;
    r.push_back({0, g_myName, true, g_myColor});
    for (auto& c : g_clients)
        if (c.id >= 0) r.push_back({c.id, c.name, c.ready, c.color});
    std::sort(r.begin() + 1, r.end(), [](const Player& a, const Player& b) { return a.id < b.id; });
    {
        std::lock_guard<std::mutex> g(g_lock);
        g_roster = r;
    }
    std::lock_guard<std::mutex> g(g_clientsLock);
    SendToClients(kRoster, EncodeRoster(r));
}

int Welcomed() {
    int n = 0;
    for (auto& c : g_clients)
        if (c.id >= 0) n++;
    return n;
}

void DropClient(size_t i) {
    Client c;
    {
        std::lock_guard<std::mutex> g(g_clientsLock);
        c = std::move(g_clients[i]);
        g_clients.erase(g_clients.begin() + i);
    }
    closesocket(c.s);
    if (c.id >= 0) {
        {
            std::lock_guard<std::mutex> g(g_lock);
            g_remotes.erase(c.id);
        }
        Event(c.name + " left the room");
        PublishRoster();
    }
}

// Returns false when the player must be dropped.
bool HostHandle(Client& c, uint8_t type, const std::string& body) {
    if (c.id < 0 && type != kHello) return false;
    switch (type) {
    case kHello: {
        if (c.id >= 0) return true;
        if (Welcomed() >= kMaxPlayers - 1) {
            SendStr(c.s, kReject, "The room is full (" + std::to_string(kMaxPlayers) + " players)");
            LOG("turned away %s: the room is full", CleanName(body.empty() ? body : body.substr(1)).c_str());
            return false;
        }
        int id = 1;
        for (;; id++) {
            bool used = false;
            for (auto& o : g_clients) used |= o.id == id;
            if (!used) break;
        }
        c.color = body.empty() ? 0 : (uint8_t)body[0] % kColors;
        c.name = CleanName(body.empty() ? body : body.substr(1));
        {
            std::lock_guard<std::mutex> g(g_clientsLock);
            c.id = id;
        }
        char b = (char)id;
        SendRaw(c.s, kWelcome, &b, 1);
        Event(c.name + " joined the room");
        PublishRoster();
        return true;
    }
    case kReady:
        c.ready = true;
        LOG("%s is ready", c.name.c_str());
        PublishRoster();
        return true;
    case kAction: {
        {
            std::lock_guard<std::mutex> g(g_lock);
            g_actions.push_back(body);
        }
        std::lock_guard<std::mutex> g(g_clientsLock);
        SendToClients(kAction, body, c.id);
        return true;
    }
    case kState: {
        if (body.size() != 1 + sizeof(FishState)) return true;
        std::string fixed = body;
        fixed[0] = (char)c.id;
        {
            std::lock_guard<std::mutex> g(g_lock);
            Remote& r = g_remotes[c.id];
            memcpy(&r.s, fixed.data() + 1, sizeof r.s);
            r.s.stage[sizeof r.s.stage - 1] = 0;
            r.t = GetTickCount();
        }
        std::lock_guard<std::mutex> g(g_clientsLock);
        SendToClients(kState, fixed, c.id);
        return true;
    }
    case kBye:
        return false;
    }
    return true;
}

void HostThread() {
    SOCKET ls = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    sockaddr_in a{};
    a.sin_family = AF_INET;
    a.sin_port = htons(kTcpPort);
    a.sin_addr.s_addr = INADDR_ANY;
    if (bind(ls, (sockaddr*)&a, sizeof a) != 0 || listen(ls, 8) != 0) {
        SetStatus("Could not open port 47322 (is another game hosting on this PC?)");
        closesocket(ls);
        g_role = Role::None;
        return;
    }
    SOCKET us = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    BOOL yes = TRUE;
    setsockopt(us, SOL_SOCKET, SO_REUSEADDR, (const char*)&yes, sizeof yes);
    sockaddr_in ua{};
    ua.sin_family = AF_INET;
    ua.sin_port = htons(kUdpPort);
    ua.sin_addr.s_addr = INADDR_ANY;
    bind(us, (sockaddr*)&ua, sizeof ua);

    std::string addrs = LocalAddresses();
    g_connected = true;
    g_myId = 0;
    PublishRoster();
    SetStatus("Room open on " + (addrs.empty() ? std::string("this PC") : addrs));

    char buf[4096];
    while (!g_stop) {
        fd_set rs;
        FD_ZERO(&rs);
        FD_SET(ls, &rs);
        FD_SET(us, &rs);
        for (auto& c : g_clients) FD_SET(c.s, &rs);
        timeval tv{0, 200000};
        if (select(0, &rs, nullptr, nullptr, &tv) <= 0) continue;

        if (FD_ISSET(ls, &rs)) {
            SOCKET s = accept(ls, nullptr, nullptr);
            if (s != INVALID_SOCKET) {
                BOOL nd = TRUE;
                setsockopt(s, IPPROTO_TCP, TCP_NODELAY, (const char*)&nd, sizeof nd);
                Client c;
                c.s = s;
                std::lock_guard<std::mutex> g(g_clientsLock);
                if (g_clients.size() < 16) g_clients.push_back(std::move(c));
                else closesocket(s);
            }
        }
        if (FD_ISSET(us, &rs)) {
            sockaddr_in from{};
            int fl = sizeof from;
            int n = recvfrom(us, buf, sizeof buf - 1, 0, (sockaddr*)&from, &fl);
            if (n > 0 && std::string(buf, n) == kQuery) {
                std::string reply = std::string(kMagic) + "|" + g_roomName + "|" + std::to_string(kTcpPort) + "|" +
                                    std::to_string(Welcomed() + 1) + "|" + std::to_string(kMaxPlayers) + "|" +
                                    (g_racing ? "1" : "0");
                sendto(us, reply.data(), (int)reply.size(), 0, (sockaddr*)&from, fl);
            }
        }
        for (size_t i = 0; i < g_clients.size();) {
            Client& c = g_clients[i];
            bool keep = true;
            if (FD_ISSET(c.s, &rs)) {
                int n = recv(c.s, buf, sizeof buf, 0);
                if (n <= 0) keep = false;
                else {
                    c.in.append(buf, n);
                    uint8_t type;
                    std::string body;
                    bool bad = false;
                    while (keep && NextFrame(c.in, type, body, bad)) keep = HostHandle(c, type, body);
                    if (bad || c.in.size() > 65536) keep = false;
                }
            }
            if (keep) i++;
            else DropClient(i);
        }
    }
    {
        std::lock_guard<std::mutex> g(g_clientsLock);
        for (auto& c : g_clients) {
            SendRaw(c.s, kBye, nullptr, 0);
            shutdown(c.s, SD_BOTH);
            closesocket(c.s);
        }
        g_clients.clear();
    }
    closesocket(us);
    closesocket(ls);
}

// ---- guest --------------------------------------------------------------------

SOCKET ConnectTo(const std::string& host, uint16_t port) {
    addrinfo hints{}, *res = nullptr;
    hints.ai_family = AF_INET;
    hints.ai_socktype = SOCK_STREAM;
    if (getaddrinfo(host.c_str(), std::to_string(port).c_str(), &hints, &res) != 0) return INVALID_SOCKET;
    SOCKET s = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    if (connect(s, res->ai_addr, (int)res->ai_addrlen) != 0) {
        closesocket(s);
        s = INVALID_SOCKET;
    }
    freeaddrinfo(res);
    return s;
}

void GuestThread(Room room) {
    SetStatus("Joining " + room.name + "...");
    SOCKET s = ConnectTo(room.address, room.port);
    if (s == INVALID_SOCKET) {
        SetStatus("Could not reach " + room.name);
        g_role = Role::None;
        return;
    }
    BOOL nd = TRUE;
    setsockopt(s, IPPROTO_TCP, TCP_NODELAY, (const char*)&nd, sizeof nd);
    g_sock = s;
    SendStr(s, kHello, std::string(1, (char)g_myColor) + g_myName);
    std::string in, body;
    char buf[4096];
    bool rejected = false, done = false;
    while (!g_stop && !done) {
        int n = recv(s, buf, sizeof buf, 0);
        if (n <= 0) break;
        in.append(buf, n);
        uint8_t type;
        bool bad = false;
        while (!done && NextFrame(in, type, body, bad)) {
            switch (type) {
            case kWelcome:
                if (!body.empty()) g_myId = (uint8_t)body[0];
                g_connected = true;
                SetStatus("In " + room.name);
                break;
            case kReject:
                rejected = true;
                SetStatus(body);
                done = true;
                break;
            case kRoster: {
                auto r = DecodeRoster(body);
                std::vector<std::string> news;
                {
                    std::lock_guard<std::mutex> g(g_lock);
                    if (!g_roster.empty()) {
                        for (auto& p : r) {
                            bool was = false;
                            for (auto& o : g_roster) was |= o.id == p.id;
                            if (!was && p.id != g_myId) news.push_back(p.name + " joined the room");
                        }
                        for (auto& o : g_roster) {
                            bool is = false;
                            for (auto& p : r) is |= o.id == p.id;
                            if (!is) news.push_back(o.name + " left the room");
                        }
                    }
                }
                for (auto& n : news) Event(n);
                std::lock_guard<std::mutex> g(g_lock);
                // Forget the fish of players who left.
                for (auto it = g_remotes.begin(); it != g_remotes.end();) {
                    bool there = false;
                    for (auto& p : r) there |= p.id == it->first;
                    it = there ? std::next(it) : g_remotes.erase(it);
                }
                g_roster = r;
                break;
            }
            case kAction: {
                std::lock_guard<std::mutex> g(g_lock);
                g_actions.push_back(body);
                break;
            }
            case kState:
                if (body.size() == 1 + sizeof(FishState) && (uint8_t)body[0] != g_myId) {
                    std::lock_guard<std::mutex> g(g_lock);
                    Remote& r = g_remotes[(uint8_t)body[0]];
                    memcpy(&r.s, body.data() + 1, sizeof r.s);
                    r.s.stage[sizeof r.s.stage - 1] = 0;
                    r.t = GetTickCount();
                }
                break;
            case kBye:
                done = true;
                break;
            }
        }
        if (bad) break;
    }
    bool wasIn = g_connected;
    std::string host = HostName();
    g_connected = false;
    g_sock = INVALID_SOCKET;
    closesocket(s);
    {
        std::lock_guard<std::mutex> g(g_lock);
        g_remotes.clear();
        g_roster.clear();
    }
    if (!g_stop && !rejected) {
        std::string why = wasIn ? host.empty() ? std::string("The room was closed") : host + " closed the room"
                                : "Could not join " + room.name;
        SetStatus(why);
        Event(why);
    }
    if (!g_stop) g_role = Role::None;
}

// ---- looking for rooms --------------------------------------------------------

void BrowseThread(std::string extra) {
    SOCKET us = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    BOOL yes = TRUE;
    setsockopt(us, SOL_SOCKET, SO_BROADCAST, (const char*)&yes, sizeof yes);
    sockaddr_in a{};
    a.sin_family = AF_INET;
    bind(us, (sockaddr*)&a, sizeof a);
    SetStatus("Looking for rooms on your network...");
    DWORD lastAsk = 0;
    std::vector<in_addr> targets;
    char buf[512];
    while (!g_stop) {
        DWORD now = GetTickCount();
        if (now - lastAsk >= 1000) {
            if (targets.empty() || now - lastAsk > 10000) targets = QueryTargets(extra);
            lastAsk = now;
            for (auto& t : targets) {
                sockaddr_in b{};
                b.sin_family = AF_INET;
                b.sin_port = htons(kUdpPort);
                b.sin_addr = t;
                sendto(us, kQuery, (int)strlen(kQuery), 0, (sockaddr*)&b, sizeof b);
            }
        }
        fd_set rs;
        FD_ZERO(&rs);
        FD_SET(us, &rs);
        timeval tv{0, 200000};
        if (select(0, &rs, nullptr, nullptr, &tv) <= 0) continue;
        sockaddr_in from{};
        int fl = sizeof from;
        int n = recvfrom(us, buf, sizeof buf - 1, 0, (sockaddr*)&from, &fl);
        if (n <= 0) continue;
        std::string msg(buf, n);
        if (msg.rfind(std::string(kMagic) + "|", 0) != 0) continue;
        std::vector<std::string> f;
        for (size_t p = 0;;) {
            size_t q = msg.find('|', p);
            f.push_back(msg.substr(p, q == std::string::npos ? q : q - p));
            if (q == std::string::npos) break;
            p = q + 1;
        }
        if (f.size() < 6) continue;
        Room r;
        r.name = f[1];
        r.port = (uint16_t)atoi(f[2].c_str());
        r.players = atoi(f[3].c_str());
        r.max = atoi(f[4].c_str());
        r.racing = f[5] == "1";
        char ip[32];
        inet_ntop(AF_INET, &from.sin_addr, ip, sizeof ip);
        r.address = ip;
        std::lock_guard<std::mutex> g(g_lock);
        bool found = false;
        for (auto& s : g_rooms) {
            // The same room can answer on several addresses (this PC, the LAN, a VPN).
            if (s.room.name == r.name && s.room.port == r.port) {
                if (r.address == "127.0.0.1") r.address = s.room.address;
                s.room = r;
                s.seen = GetTickCount();
                found = true;
                break;
            }
        }
        if (!found) {
            g_rooms.push_back({r, GetTickCount()});
            LOG("found room: %s at %s", r.name.c_str(), r.address.c_str());
        }
    }
    closesocket(us);
}

}  // namespace

static void Launch(Role role, const std::string& name, int color) {
    Stop();
    g_stop = false;
    g_myName = CleanName(name);
    g_myColor = color >= 0 && color < kColors ? color : 0;
    g_role = role;
    g_myId = -1;
    g_racing = false;
    std::lock_guard<std::mutex> g(g_lock);
    g_roster.clear();
    g_actions.clear();
    g_events.clear();
    g_remotes.clear();
    g_rooms.clear();
}

void HostStart(const std::string& myName, int myColor) {
    if (!WsaUp()) return SetStatus("Networking is not available");
    Launch(Role::Host, myName, myColor);
    g_roomName = g_myName + "'s room";
    g_thread = std::thread(HostThread);
}

void SetRacing(bool racing) { g_racing = racing; }

void BrowseStart(const std::string& myName, int myColor, const std::string& extraAddress) {
    if (!WsaUp()) return SetStatus("Networking is not available");
    Launch(Role::Browsing, myName, myColor);
    g_thread = std::thread(BrowseThread, extraAddress);
}

std::vector<Room> Rooms() {
    std::lock_guard<std::mutex> g(g_lock);
    std::vector<Room> out;
    DWORD now = GetTickCount();
    for (auto& s : g_rooms)
        if (now - s.seen < 3500) out.push_back(s.room);
    return out;
}

void JoinRoom(const Room& room) {
    std::string name = g_myName;
    Launch(Role::Guest, name, g_myColor);
    g_roomName = room.name;
    g_thread = std::thread(GuestThread, room);
}

void SetReady() {
    SOCKET s = g_sock;
    if (s != INVALID_SOCKET) SendRaw(s, kReady, nullptr, 0);
}

void Stop() {
    if (!g_thread.joinable()) return;
    bool active = g_role != Role::None;
    g_stop = true;
    SOCKET s = g_sock;
    if (s != INVALID_SOCKET) {
        SendRaw(s, kBye, nullptr, 0);
        shutdown(s, SD_BOTH);
    }
    g_thread.join();
    g_role = Role::None;
    g_connected = false;
    g_myId = -1;
    {
        std::lock_guard<std::mutex> g(g_lock);
        g_roster.clear();
        g_remotes.clear();
    }
    if (active) SetStatus("Not connected");
}

void Shutdown() {
    g_stop = true;
    SOCKET s = g_sock;
    if (s != INVALID_SOCKET) shutdown(s, SD_BOTH);
    if (g_thread.joinable()) g_thread.detach();
}

Role GetRole() { return g_role; }
bool Connected() { return g_connected; }
int MyId() { return g_myId; }

std::string Status() {
    std::lock_guard<std::mutex> g(g_lock);
    return g_status;
}

std::string HostName() {
    std::lock_guard<std::mutex> g(g_lock);
    return g_roster.empty() ? std::string() : g_roster[0].name;
}

std::vector<Player> Roster() {
    std::lock_guard<std::mutex> g(g_lock);
    return g_roster;
}

std::string NameOf(int id) {
    std::lock_guard<std::mutex> g(g_lock);
    for (auto& p : g_roster)
        if (p.id == id) return p.name;
    return "Player " + std::to_string(id + 1);
}

bool PopEvent(std::string& text) {
    std::lock_guard<std::mutex> g(g_lock);
    if (g_events.empty()) return false;
    text = g_events.front();
    g_events.pop_front();
    return true;
}

void SendAction(const std::string& action) {
    if (g_role == Role::Host) {
        std::lock_guard<std::mutex> g(g_clientsLock);
        SendToClients(kAction, action);
    } else {
        SOCKET s = g_sock;
        if (s != INVALID_SOCKET) SendStr(s, kAction, action);
    }
}

bool PopAction(std::string& action) {
    std::lock_guard<std::mutex> g(g_lock);
    if (g_actions.empty()) return false;
    action = g_actions.front();
    g_actions.pop_front();
    return true;
}

void SendState(const FishState& st) {
    int id = g_myId;
    if (id < 0) return;
    std::string body(1 + sizeof st, '\0');
    body[0] = (char)id;
    memcpy(&body[1], &st, sizeof st);
    if (g_role == Role::Host) {
        std::lock_guard<std::mutex> g(g_clientsLock);
        SendToClients(kState, body);
    } else {
        SOCKET s = g_sock;
        if (s != INVALID_SOCKET) SendStr(s, kState, body);
    }
}

std::vector<RemoteFish> Remotes() {
    std::vector<RemoteFish> out;
    std::lock_guard<std::mutex> g(g_lock);
    DWORD now = GetTickCount();
    for (auto& [id, r] : g_remotes) {
        if (id == g_myId) continue;
        std::string name = "Player " + std::to_string(id + 1);
        int color = 0;
        for (auto& p : g_roster)
            if (p.id == id) name = p.name, color = p.color;
        out.push_back({id, name, color, r.s, now - r.t});
    }
    return out;
}

}  // namespace net
