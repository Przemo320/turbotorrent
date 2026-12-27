import 'dart:convert';
import 'dart:io';

class SharedPreferences {
  final File _file;
  final Map<String, dynamic> _data;

  SharedPreferences._(this._file, this._data);

  static SharedPreferences? _instance;

  static Future<SharedPreferences> getInstance() async {
    if (_instance != null) return _instance!;

    final appData = Platform.environment['APPDATA'] ??
        Platform.environment['USERPROFILE'] ??
        Directory.systemTemp.path;
    final dir = Directory('$appData${Platform.pathSeparator}TurboTorrent');
    if (!dir.existsSync()) {
      dir.createSync(recursive: true);
    }
    final file = File(
      '${dir.path}${Platform.pathSeparator}shared_preferences.json',
    );

    Map<String, dynamic> loaded = <String, dynamic>{};
    if (file.existsSync()) {
      try {
        final raw = await file.readAsString();
        final decoded = jsonDecode(raw);
        if (decoded is Map<String, dynamic>) {
          loaded = decoded;
        }
      } catch (_) {}
    }

    _instance = SharedPreferences._(file, loaded);
    return _instance!;
  }

  String? getString(String key) => _data[key]?.toString();
  int? getInt(String key) => (_data[key] as num?)?.toInt();
  bool? getBool(String key) => _data[key] as bool?;
  double? getDouble(String key) => (_data[key] as num?)?.toDouble();

  List<String>? getStringList(String key) {
    final val = _data[key];
    if (val is List) {
      return val.map((e) => e.toString()).toList();
    }
    return null;
  }

  Future<bool> setString(String key, String value) async {
    _data[key] = value;
    return _flush();
  }

  Future<bool> setInt(String key, int value) async {
    _data[key] = value;
    return _flush();
  }

  Future<bool> setBool(String key, bool value) async {
    _data[key] = value;
    return _flush();
  }

  Future<bool> setDouble(String key, double value) async {
    _data[key] = value;
    return _flush();
  }

  Future<bool> setStringList(String key, List<String> value) async {
    _data[key] = value;
    return _flush();
  }

  Future<bool> _flush() async {
    try {
      await _file.writeAsString(
        const JsonEncoder.withIndent('  ').convert(_data),
      );
      return true;
    } catch (_) {
      return false;
    }
  }
}
