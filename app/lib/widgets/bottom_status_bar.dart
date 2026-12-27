import 'package:flutter/material.dart';

import '../state/app_controller.dart';
import '../theme.dart';

class BottomStatusBar extends StatelessWidget {
  final AppController controller;

  const BottomStatusBar({super.key, required this.controller});

  @override
  Widget build(BuildContext context) {
    final l = controller.l10n;
    final activeCount =
        controller.torrents.where((t) => t.isActiveDownload).length;
    final queuedCount = controller.torrents.where((t) => t.isQueued).length;

    return Container(
      height: 36,
      padding: const EdgeInsets.symmetric(horizontal: 20),
      decoration: const BoxDecoration(
        color: kBackgroundColor,
        border: Border(top: BorderSide(color: kBorderColor)),
      ),
      child: Row(
        children: [
          Container(
            width: 8,
            height: 8,
            decoration: BoxDecoration(
              color: controller.killswitchActive
                  ? Colors.redAccent
                  : (controller.daemonConnected
                      ? Colors.greenAccent
                      : kTextSecondary),
              shape: BoxShape.circle,
            ),
          ),
          const SizedBox(width: 8),
          Expanded(
            child: SingleChildScrollView(
              scrollDirection: Axis.horizontal,
              child: Row(
                children: [
                  Text(
                    controller.killswitchActive
                        ? l.tr('Blokada VPN aktywna – brak interfejsu',
                            'VPN kill-switch active – interface down')
                        : (controller.daemonConnected
                            ? 'DHT: ${controller.dhtNodes}  •  Port: ${controller.listenPort}'
                            : l.tr('Tryb gotowości', 'Ready')),
                    style: TextStyle(
                      color: controller.killswitchActive
                          ? Colors.redAccent
                          : kTextSecondary,
                      fontSize: 11.5,
                      fontWeight: controller.killswitchActive
                          ? FontWeight.w700
                          : FontWeight.w500,
                    ),
                  ),
                  if (controller.boundInterfaceIp != null &&
                      controller.boundInterfaceIp!.isNotEmpty) ...[
                    const SizedBox(width: 12),
                    Text(
                      'IP: ${controller.boundInterfaceIp}',
                      style:
                          const TextStyle(color: kAccentGlow, fontSize: 11.5),
                    ),
                  ],
                  const SizedBox(width: 14),
                  Text(
                    '${l.tr('Aktywne', 'Active')}: $activeCount  •  ${l.tr('Kolejka', 'Queued')}: $queuedCount',
                    style:
                        const TextStyle(color: kTextSecondary, fontSize: 11.5),
                  ),
                ],
              ),
            ),
          ),
          const SizedBox(width: 12),
          Text(
            '↓ ${formatSpeed(controller.globalDlBps)}   ↑ ${formatSpeed(controller.globalUlBps)}',
            style: const TextStyle(
              color: kTextPrimary,
              fontSize: 12,
              fontWeight: FontWeight.w700,
            ),
          ),
        ],
      ),
    );
  }
}
