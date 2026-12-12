@echo off
chcp 65001 >nul
title Whisper GUI - Build
echo ============================================
echo  Whisper GUI - 建置中
echo  自動偵測 CUDA，失敗自動降級 CPU
echo ============================================
echo.

set LIBCLANG_PATH=C:\Program Files\LLVM\bin
set PATH=C:\Program Files\CMake\bin;%PATH%

REM ── 階段一：嘗試 CUDA 編譯 ──────────────────────────────
echo [1/2] 嘗試 CUDA 編譯...
set CUDAARCHS=86
set CMAKE_CUDA_ARCHITECTURES=86
set NVCC_PREPEND_FLAGS=--allow-unsupported-compiler

cargo build --features cuda
if %ERRORLEVEL% EQU 0 goto :success

echo.
echo [!] CUDA 編譯失敗（可能無 NVCC 或無 GPU），自動降級 CPU...
echo.

REM ── 階段二：降級 CPU-only 編譯 ──────────────────────────
echo [2/2] CPU-only 編譯...
cargo build
if %ERRORLEVEL% NEQ 0 (
    echo.
    echo [失敗] 兩種方式皆無法編譯，請檢查環境。
    pause
    exit /b 1
)

:success
echo.
echo ============================================
echo  ✓ 建置成功！
echo  執行：cargo run
echo ============================================
pause
