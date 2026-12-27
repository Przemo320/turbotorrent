import 'package:flutter/material.dart';

// ==========================================
// PALETA KOLORÓW TURBOTORRENT (CZARNE TŁO, GRANATOWE AKCENTY)
// ==========================================
const Color kBackgroundColor = Color(0xFF000000);
const Color kSurfaceColor = Color(0xFF0F1B33);
const Color kSurfaceActive = Color(0xFF15294F);
const Color kBorderColor = Color(0xFF1E3563);
const Color kPrimaryColor = Color(0xFF2F6BFF);
const Color kAccentGlow = Color(0xFF5C93FF);
const Color kBubbleColor = Color(0xFF16326B);
const Color kTextPrimary = Colors.white;
const Color kTextSecondary = Color(0xFF8DA2C8);

String formatBytes(int bytes) {
  if (bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  double v = bytes.toDouble();
  int idx = 0;
  while (v >= 1024.0 && idx < units.length - 1) {
    v /= 1024.0;
    idx++;
  }
  final decimals = idx == 0 ? 0 : (v >= 100 ? 1 : 2);
  return '${v.toStringAsFixed(decimals)} ${units[idx]}';
}

String formatSpeed(int bytesPerSec) {
  if (bytesPerSec <= 0) return '0.00 MB/s';
  final mb = bytesPerSec / (1024.0 * 1024.0);
  if (mb >= 1.0) {
    return '${mb.toStringAsFixed(2)} MB/s';
  }
  final kb = bytesPerSec / 1024.0;
  return '${kb.toStringAsFixed(1)} KB/s';
}

String formatSpeedMbFixed(int bytesPerSec) {
  final mb = bytesPerSec / (1024.0 * 1024.0);
  return '${mb.toStringAsFixed(2)} MB/s';
}

String formatEta(int? seconds) {
  if (seconds == null) return '∞';
  if (seconds <= 0) return 'Gotowe';
  if (seconds >= 86400 * 7) return '> 7d';
  final h = seconds ~/ 3600;
  final m = (seconds % 3600) ~/ 60;
  final s = seconds % 60;
  if (h > 0) {
    return '${h}h ${m.toString().padLeft(2, '0')}m';
  }
  if (m > 0) {
    return '${m}m ${s.toString().padLeft(2, '0')}s';
  }
  return '${s}s';
}

Color statusColorForState(String state) {
  switch (state) {
    case 'downloading':
    case 'fetching_metadata':
    case 'checking':
      return kAccentGlow;
    case 'seeding':
      return Colors.greenAccent;
    case 'paused':
      return Colors.amberAccent;
    case 'queued':
      return const Color(0xFF7FA6FF);
    case 'error':
      return Colors.redAccent;
    default:
      return kTextSecondary;
  }
}

String statusLabelForState(String state) {
  switch (state) {
    case 'checking':
      return 'Sprawdzanie plików';
    case 'fetching_metadata':
      return 'Łączenie z magnet';
    case 'downloading':
      return 'Pobieranie';
    case 'seeding':
      return 'Udostępnianie';
    case 'paused':
      return 'Wstrzymano';
    case 'queued':
      return 'W kolejce';
    case 'error':
      return 'Błąd';
    default:
      return state;
  }
}

IconData statusIconForState(String state) {
  switch (state) {
    case 'checking':
      return Icons.verified_outlined;
    case 'fetching_metadata':
      return Icons.hub_outlined;
    case 'downloading':
      return Icons.downloading_rounded;
    case 'seeding':
      return Icons.cloud_upload_outlined;
    case 'paused':
      return Icons.pause_circle_outline_rounded;
    case 'queued':
      return Icons.schedule_rounded;
    case 'error':
      return Icons.error_outline_rounded;
    default:
      return Icons.bolt_rounded;
  }
}

Color colorFromHex(String hex, {Color fallback = kAccentGlow}) {
  final cleaned = hex.trim().replaceAll('#', '');
  if (cleaned.length == 6) {
    final val = int.tryParse('FF$cleaned', radix: 16);
    if (val != null) return Color(val);
  } else if (cleaned.length == 8) {
    final val = int.tryParse(cleaned, radix: 16);
    if (val != null) return Color(val);
  }
  return fallback;
}
