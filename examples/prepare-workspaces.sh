#!/bin/sh
# Provision a dedicated filesystem for the optional Linux single-user workspace.
set -eu
: "${FASTLLM_HUB_AGENT_HOME:?Set FASTLLM_HUB_AGENT_HOME to the configured Agent directory}"
test "$(id -u)" = 0
cd "$FASTLLM_HUB_AGENT_HOME"
case "$(uname -sm)" in 'Linux x86_64') ;; *) exit 1;; esac
umask 022
j=workspace-runtime
test ! -L "$j"
install -d -m 755 "$j" "$j/bin" "$j/dev" "$j/etc" "$j/usr" "$j/agents" "$j/lib64" "$j/lib/x86_64-linux-gnu"
install -d -m 1777 "$j/tmp"
for sub in home workspace;do
  if [ ! -d "$j/$sub" ]; then install -d -m 700 -o 61330 -g 61330 "$j/$sub"; fi
done
for device in null zero urandom;do
  if [ ! -c "$j/dev/$device" ];then cp -a "/dev/$device" "$j/dev/";fi
done
for file in /lib64/ld-linux-x86-64.so.2 /lib/x86_64-linux-gnu/libstdc++.so.6 /lib/x86_64-linux-gnu/libgcc_s.so.1 /lib/x86_64-linux-gnu/libm.so.6 /lib/x86_64-linux-gnu/libdl.so.2 /lib/x86_64-linux-gnu/libc.so.6 /lib/x86_64-linux-gnu/libpthread.so.0 /lib/x86_64-linux-gnu/librt.so.1 /lib/x86_64-linux-gnu/libz.so.1; do
  install -m 755 "$file" "$j$file"
done
install -m 755 /bin/sh "$j/bin/sh"
install -m 755 node/bin/node "$j/bin/node"
for pkg in packages/dsh/*; do
  [ -d "$pkg/node_modules" ] || continue
  target="$j/agents/${pkg#packages/}"
  if [ ! -d "$target" ]; then
    mkdir -p "$j/agents/dsh"
    stage=$(mktemp -d "$j/agents/dsh/.install-XXXXXXXX")
    cp -a --reflink=auto "$pkg/node_modules" "$stage/"
    chmod 755 "$stage"
    mv -T "$stage" "$target"
  fi
  rg="$target/node_modules/@vscode/ripgrep-linux-x64/bin/rg"
  if [ -x "$rg" ]; then install -m 755 "$rg" "$j/bin/rg";fi
done
if [ ! -x "$j/bin/rg" ];then install -m 755 "$(command -v rg)" "$j/bin/rg";fi
chroot --userspec=61330:61330 --groups=61330 "$j" /bin/node -v
