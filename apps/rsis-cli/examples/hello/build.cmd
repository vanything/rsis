@echo off
setlocal
set HERE=%~dp0

if not exist "%HERE%app" mkdir "%HERE%app"

echo compiling hello.exe with rustc...
rustc --edition 2021 -O -C debuginfo=0 -C strip=symbols "%HERE%app-src\main.rs" -o "%HERE%app\hello.exe"
if errorlevel 1 exit /b 1

echo building the installer package...
cargo run -q --manifest-path "%HERE%..\..\..\..\Cargo.toml" -p rsis-cli -- build "%HERE%installer.toml"
if errorlevel 1 exit /b 1

for %%F in ("%HERE%out\*.exe") do set SETUP=%%F
echo.
echo ready: %SETUP%
echo install:   "%SETUP%" --silent
echo run:       "%%LOCALAPPDATA%%\Programs\RSIS Hello\hello.exe"
echo uninstall: "%%LOCALAPPDATA%%\Programs\RSIS Hello\.rsis\uninstall.exe" --silent
endlocal
