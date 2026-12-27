#!/bin/bash
# 测 ClashMimoV1 App + mihomo 内核 RSS 合计（MB）。打包并打开 App 后运行。
set -u
total_kb=0
found=0
while read -r pid rss comm; do
  case "$comm" in
    *ClashMimoV1*|*clash-mimo-v1*|*mihomo*)
      mb=$(awk -v k="$rss" 'BEGIN{printf "%.1f", k/1024}')
      echo "pid=$pid rss=${mb}MB $comm"
      total_kb=$((total_kb + rss)); found=1 ;;
  esac
done <<PS
$(ps -axo pid=,rss=,comm=)
PS
if [ "$found" = 0 ]; then echo "未找到 ClashMimoV1/mihomo 进程，先打开 App 再测"; exit 1; fi
awk -v k="$total_kb" 'BEGIN{printf "合计 RSS: %.1f MB\n", k/1024}'
