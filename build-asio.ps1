# Builds Winteria with ASIO output (Windows). Needs, outside this repository:
#   - the Steinberg ASIO SDK, unpacked (never commit it: its licence forbids redistribution);
#   - MSYS2 with mingw-w64-x86_64-gcc and mingw-w64-clang-x86_64-clang (libclang for bindgen).
# The exe lands in target\asio\release and needs no MinGW DLLs (libstdc++ is linked in).
param(
    [string]$Sdk = "$env:USERPROFILE\asiosdk\ASIOSDK",
    [string]$Msys = "C:\msys64"
)
$ErrorActionPreference = 'Stop'
if (-not (Test-Path "$Sdk\common\asio.h")) { throw "ASIO SDK not found in $Sdk" }
$sdkFwd = $Sdk -replace '\\', '/'
# MinGW first: its gcc links and its g++ builds the SDK; clang64 gives libclang its DLLs
$env:PATH = "$Msys\mingw64\bin;$Msys\clang64\bin;" + $env:PATH
$env:CARGO_TARGET_DIR = "$PSScriptRoot\target\asio"
$env:CPAL_ASIO_DIR = $Sdk
$env:LIBCLANG_PATH = "$Msys\clang64\bin"
# the 2.3.5 SDK includes its headers from its root, which asio-sys does not add
$env:CXXFLAGS_x86_64_pc_windows_gnu = "-I$sdkFwd"
$env:BINDGEN_EXTRA_CLANG_ARGS = "-I$sdkFwd --target=x86_64-w64-mingw32"
# libstdc++ goes into the exe (a static group at the end of the link); asio-sys's own
# dynamic -lstdc++ is replaced by msvcrt, which is linked anyway
$env:CXXSTDLIB = 'msvcrt'
$static = '-lstdc++ -lwinpthread -lssp -lmingwex -lmingw32 -lgcc -lgcc_eh' -split ' ' | ForEach-Object { "-C link-arg=$_" }
$env:RUSTFLAGS = (@("-C dlltool=$Msys\mingw64\bin\dlltool.exe", '-C link-arg=-static-libgcc', '-C link-arg=-Wl,-Bstatic', '-C link-arg=-Wl,--start-group') +
    $static + @('-C link-arg=-Wl,--end-group', '-C link-arg=-Wl,-Bdynamic', '-C link-arg=-lmsvcrt', '-C link-arg=-lkernel32')) -join ' '
Push-Location $PSScriptRoot
try {
    cargo build --release --bin WinteriaDaw --features asio
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
    $deps = & "$Msys\mingw64\bin\objdump.exe" -p target\asio\release\WinteriaDaw.exe | Select-String 'DLL Name: lib'
    if ($deps) { throw "the exe still needs MinGW DLLs: $deps" }
    Write-Host "OK: target\asio\release\WinteriaDaw.exe"
} finally { Pop-Location }
