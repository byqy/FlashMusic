# FlashMusic 一键编译并打包 NSIS 轻量安装器
$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
Push-Location $Root
try {
    # 从 Cargo.toml 自动解析当前版本号，避免打包脚本与清单版本号脱节
    $CargoToml = Get-Content (Join-Path $Root "Cargo.toml") -Raw
    if ($CargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
        throw "无法从 Cargo.toml 解析 version 字段"
    }
    $AppVersion = $Matches[1]
    Write-Host "目标发布版本：v$AppVersion" -ForegroundColor Cyan

    Write-Host "[1/3] 运行单元测试..." -ForegroundColor Cyan
    cargo test
    if ($LASTEXITCODE -ne 0) { throw "cargo test 失败" }

    Write-Host "[2/3] 编译 Release 产物..." -ForegroundColor Cyan
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release 失败" }

    $ExePath = Join-Path $Root "target\release\flash-music.exe"
    $ExeSizeMB = [Math]::Round((Get-Item $ExePath).Length / 1MB, 2)
    Write-Host "已生成二进制：$ExePath ($ExeSizeMB MB)" -ForegroundColor Green

    Write-Host "[3/3] 探测 makensis.exe 并构建安装包..." -ForegroundColor Cyan
    $TauriNsis = Get-ChildItem -Path "$env:LOCALAPPDATA\tauri" -Filter "NSIS*" -Directory -ErrorAction SilentlyContinue |
        Sort-Object Name -Descending |
        ForEach-Object { Join-Path $_.FullName "makensis.exe" }
    $Candidates = @(
        (Get-Command makensis.exe -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -ErrorAction SilentlyContinue),
        "C:\Program Files (x86)\NSIS\makensis.exe",
        "C:\Program Files\NSIS\makensis.exe",
        "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe"
    ) + $TauriNsis
    $MakeNsis = $Candidates | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
    if (-not $MakeNsis) {
        throw "未在本机找到 makensis.exe，请安装 NSIS 后重试。"
    }

    $DistDir = Join-Path $Root "dist"
    if (-not (Test-Path $DistDir)) {
        New-Item -ItemType Directory -Path $DistDir | Out-Null
    }

    & $MakeNsis /INPUTCHARSET UTF8 "/DAPP_VERSION=$AppVersion" (Join-Path $Root "installer\flash-music.nsi")
    if ($LASTEXITCODE -ne 0) { throw "makensis 打包失败" }

    $SetupPath = Join-Path $DistDir "FlashMusic_${AppVersion}_x64-setup.exe"
    # 避免工作区处于低完整性沙盒目录时生成的 exe 继承 Low Mandatory Level，导致安装/运行时被系统降权拦截
    & icacls $ExePath /setintegritylevel Medium 2>&1 | Out-Null
    & icacls $SetupPath /setintegritylevel Medium 2>&1 | Out-Null
    $SetupSizeMB = [Math]::Round((Get-Item $SetupPath).Length / 1MB, 2)
    Write-Host "打包完成：$SetupPath ($SetupSizeMB MB)" -ForegroundColor Green
}
finally {
    Pop-Location
}
