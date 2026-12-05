# MyApp verification package

This directory is a small end-to-end test for `rsis`.

```text
MyApp\
  installer.toml
  app.ico
  src\main.rs
  build-app.ps1
  dist\MyApp.exe
```

## Rebuild the demo app

```powershell
cd D:\work\rs\rsi\MyApp
.\build-app.ps1
.\dist\MyApp.exe --check
```

## Validate and package

```powershell
cd D:\work\rs\rsi\MyApp
rsis validate installer.toml
rsis plan installer.toml
rsis build installer.toml
```

The generated setup is:

```text
D:\work\rs\rsi\MyApp\out\MyApp-Setup.exe
```

## Test the installer

```powershell
.\out\MyApp-Setup.exe
```

GUI install goes to:

```text
%LOCALAPPDATA%\Programs\MyApp\MyApp.exe
```

It creates desktop and Start-menu shortcuts, and writes:

```text
HKCU\Software\RSIS\Examples\MyApp
```

Silent install/repair/uninstall:

```powershell
.\out\MyApp-Setup.exe --silent
.\out\MyApp-Setup.exe --silent --repair
.\out\MyApp-Setup.exe --uninstall --silent
```

Inspect the package:

```powershell
rsis inspect .\out\MyApp-Setup.exe --files
rsis inspect .\out\MyApp-Setup.exe --actions
rsis inspect .\out\MyApp-Setup.exe --verify
```
