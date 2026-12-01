@echo off
rem Builds ffmod.dll (32-bit) with the Visual Studio Build Tools.
setlocal
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
set "VS="
if exist "%VSWHERE%" for /f "delims=" %%i in ('"%VSWHERE%" -latest -products * -property installationPath') do set "VS=%%i"
if not defined VS set "VS=%ProgramFiles(x86)%\Microsoft Visual Studio\18\BuildTools"
call "%VS%\VC\Auxiliary\Build\vcvars32.bat" >nul || exit /b 1
cd /d "%~dp0"
if not exist build mkdir build
cl /nologo /O2 /MT /W3 /EHsc /std:c++17 /LD /DWIN32_LEAN_AND_MEAN /Fobuild\ /Febuild\ffmod.dll src\*.cpp /link ws2_32.lib user32.lib gdi32.lib kernel32.lib ole32.lib advapi32.lib msimg32.lib windowscodecs.lib /DEF:src\ffmod.def || exit /b 1
echo built build\ffmod.dll
