#!/bin/sh
set -eu
case "$*" in
    'connect 127.0.0.1:5588')
        case "${0##*/}" in
            disconnected) echo "not connected to $2" ;;
            delayed) echo "connected to $2" ;;
            *) echo "already connected to $2" ;;
        esac
        ;;
    '-s 127.0.0.1:5588 shell getprop sys.boot_completed')
        case "${0##*/}" in
            booting) echo 0 ;;
            stalled) exec sleep 10 ;;
            delayed)
                if [ -f "$0.first" ]; then
                    echo 1
                else
                    : > "$0.first"
                    echo 0
                fi
                ;;
            *) printf '1\r\n' ;;
        esac
        ;;
    *) exit 2 ;;
esac
