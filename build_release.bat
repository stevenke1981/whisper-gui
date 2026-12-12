@echo off
chcp 65001 >nul
title Whisper GUI - Build Release
echo ============================================
echo  Whisper GUI - Release 建置
echo  自動偵測 CUDA，失敗自動降級 CPU
echo ============================================
echo.

set LIBCLANG_PATH=C:\Program Files\LLVM\bin
set PATH=C:\Program Files\CMake\bin;%PATH%

REM ── 階段一：嘗試 CUDA 編譯 ──────────────────────────────
echo [1/2] 嘗試 CUDA Release 編譯...
set CUDAARCHS=86
set CMAKE_CUDA_ARCHITECTURES=86
set NVCC_PREPEND_FLAGS=--allow-unsupported-compiler

cargo build --release --features cuda
if %ERRORLEVEL% EQU 0 goto :success

echo.
echo [!] CUDA 編譯失敗，自動降級 CPU...
echo.

REM ── 階段二：降級 CPU-only 編譯 ──────────────────────────
echo [2/2] CPU-only Release 編譯...
cargo build --release
if %ERRORLEVEL% NEQ 0 (
    echo.
    echo [失敗] 兩種方式皆無法編譯。
    pause
    exit /b 1
)

:success
echo.
echo ============================================
echo  ✓ 建置成功！
echo  執行檔：target\release\whisper-gui.exe
echo ============================================
pause
