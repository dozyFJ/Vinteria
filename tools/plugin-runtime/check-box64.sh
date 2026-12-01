#!/usr/bin/env bash
# Build the ARM64 CPU translator and prove it can execute an x86-64 guest.
set -euo pipefail

if [[ $(uname -m) != aarch64 ]]; then
    echo 'This test needs a native ARM64 Linux runner.' >&2
    exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
source_dir="$work/box64"
build_dir="$work/build"
git clone --depth 1 --branch v0.4.4 https://github.com/ptitSeb/box64.git "$source_dir"
test "$(git -C "$source_dir" rev-parse HEAD)" = 2f130fab1d6e1a4ee8a71dc60cfdfcc839ad192a
cmake -S "$source_dir" -B "$build_dir" -G Ninja \
    -DARM64=ON -DWINLATOR_GLIBC=ON -DCMAKE_BUILD_TYPE=Release
cmake --build "$build_dir" --target box64 --parallel 4

cat > "$work/guest.S" <<'GUEST'
.global _start
.text
_start:
    mov $1, %eax
    mov $1, %edi
    lea message(%rip), %rsi
    mov $(message_end - message), %edx
    syscall
    mov $60, %eax
    xor %edi, %edi
    syscall

.section .rodata
message: .ascii "winteria-x86-64-guest-ok\n"
message_end:
GUEST
x86_64-linux-gnu-as -o "$work/guest.o" "$work/guest.S"
x86_64-linux-gnu-ld -static -o "$work/guest" "$work/guest.o"
BOX64_DYNAREC=1 BOX64_LOG=0 "$build_dir/box64" "$work/guest" > "$work/output"
grep -Fx 'winteria-x86-64-guest-ok' "$work/output"
