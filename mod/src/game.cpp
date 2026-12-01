#include "game.h"

namespace game {

void* LoadScreen(const char* xmlPath) {
    // Same steps as App::init (0x42e509): allocate, construct, run the virtual base's
    // init, load the XML, and make the App listen to its buttons.
    void* obj = Alloc(kScreenSize);
    if (!obj) return nullptr;
    obj = ScreenCtor(obj, 1);

    char* o = (char*)obj;
    int* vbtable = *(int**)(o + 4);
    void* vbase = o + 4 + vbtable[1];
    using InitFn = void(__thiscall*)(void*);
    InitFn init = **(InitFn**)vbase;
    init(vbase);

    using LoadFn = void(__thiscall*)(void*, Str);
    LoadFn load = (LoadFn)((*(void***)obj)[0xf0 / 4]);
    load(obj, MakeStr(xmlPath));  // the game frees the string

    SetListener(obj, (char*)App() + 0xc);
    return obj;
}

}  // namespace game
