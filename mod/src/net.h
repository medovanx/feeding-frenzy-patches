// Online rooms for up to five players: one hosts a room, the others find it and join.
//
// Finding rooms: a player looking for rooms asks on UDP port 47321 ("FFLAN2?", sent to
// every network's broadcast address, to this PC and to the address in ffmod.ini); every
// open room answers with its name, port, player count and whether it is racing.
//
// In a room the host is the hub: each player talks to the host over TCP 47322 with short
// messages, [u16 length][u8 type][payload], and the host passes on what the others need
// (the room's player list with everyone's name and fish colour, each fish's position and
// score, the race's start).
#pragma once
#include <cstdint>
#include <string>
#include <vector>

namespace net {

constexpr int kMaxPlayers = 5;
constexpr int kColors = 9;   // fish colours: 0 is the fish as drawn, 1-8 tints

enum class Role { None, Host, Guest, Browsing };

struct FishState {
    char stage[64];   // stage friendly name; empty when not in a stage
    float x, y;       // world position
    float sx, sy;     // scale; sx < 0 means facing right
    int32_t score;
    uint8_t alive;
    uint8_t mode;     // 0 normal, 1 time attack
};

struct Room {
    std::string name;      // "Host's room"
    std::string address;   // where it answered from
    uint16_t port = 0;
    int players = 0;
    int max = kMaxPlayers;
    bool racing = false;
};

struct Player {
    int id = 0;            // 0 is the host
    std::string name;
    bool ready = false;
    int color = 0;
};

struct RemoteFish {
    int id;
    std::string name;
    int color;
    FishState state;
    uint32_t ageMs;        // since the last update
};

void HostStart(const std::string& myName, int myColor);
void SetRacing(bool racing);    // host: rooms list shows the room as racing
void BrowseStart(const std::string& myName, int myColor, const std::string& extraAddress);
std::vector<Room> Rooms();      // rooms answering right now, in the order they were found
void JoinRoom(const Room& room);
void SetReady();
void Stop();       // leave the room (or close it, or stop looking)
void Shutdown();   // the game is closing: let the network thread go without waiting

Role GetRole();
bool Connected();          // host: the room is open; guest: in the room
int MyId();
std::string Status();      // one line for the screen
std::string HostName();
std::vector<Player> Roster();   // everyone in the room, the host first
std::string NameOf(int id);
bool PopEvent(std::string& text);   // "Ann joined the room" and the like

void SendAction(const std::string& action);   // host: to everyone; guest: to the host, who passes it on
bool PopAction(std::string& action);          // actions another player asked this game to run

void SendState(const FishState& s);
std::vector<RemoteFish> Remotes();

}  // namespace net
