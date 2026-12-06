#!/bin/sh
LOG=/var/log/iwlwifi-resume.log
echo "$(date -Is) action=$1" >> "$LOG"
case "$1" in
  pre)
    nmcli networking off 2>/dev/null || true
    sleep 1
    modprobe -r iwlmld 2>>"$LOG" || true
    modprobe -r iwlwifi 2>>"$LOG" || true
    ;;
  post)
    modprobe iwlwifi 2>>"$LOG" || true
    modprobe iwlmld 2>>"$LOG" || true
    sleep 1
    nmcli networking on 2>/dev/null || true
    systemctl restart NetworkManager 2>/dev/null || true
    ;;
esac
