#!/system/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# KernelSU runs this before a soft reboot, then stops and starts Android's services and runs service.sh again.
# The engine must be gone by then: the restart is no crash, and nothing may be in netd's way when it starts.
sh "${0%/*}/service.sh" --stop
