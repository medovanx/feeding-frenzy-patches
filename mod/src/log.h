#pragma once
#include <cstdio>

void LogLine(const char* fmt, ...);
#define LOG(...) LogLine(__VA_ARGS__)
