import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/desktop/pages/desktop_setting_page.dart';
import 'package:flutter_hbb/desktop/widgets/shared_audio_menu.dart';
import 'package:flutter_hbb/generated_bridge.dart';
import 'package:flutter_hbb/models/platform_model.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get/get.dart';

const browser = 'Application: browser.exe [11:100]';
const game = 'Application: game.exe [22:200]';

class _Binding extends Fake implements RustdeskImpl {
  String current = browser;
  List<String> sources = [browser, game];

  @override
  String translate({required String name, required String locale, dynamic hint}) => name;

  @override
  bool mainAudioSupportLoopback({dynamic hint}) => true;

  @override
  Future<List<String>> mainGetSoundInputs({dynamic hint}) async => sources;

  @override
  Future<String> mainGetOption({required String key, dynamic hint}) async => current;

  @override
  Future<void> mainSetOption({required String key, required String value, dynamic hint}) async {
    expect(key, 'audio-input');
    current = value;
  }

  @override
  bool isIncomingOnly({dynamic hint}) => true;
  @override
  bool isOutgoingOnly({dynamic hint}) => false;
  @override
  bool isDisableSettings({dynamic hint}) => false;
  @override
  bool isDisableAccount({dynamic hint}) => true;
  @override
  bool isCustomClient({dynamic hint}) => true;
  @override
  bool mainHasHwcodec({dynamic hint}) => false;
  @override
  bool mainHasVram({dynamic hint}) => false;
  @override
  bool mainIsInstalled({dynamic hint}) => false;
  @override
  bool mainIsOptionFixed({required String key, dynamic hint}) => false;
  @override
  String mainGetBuildinOption({required String key, dynamic hint}) => '';
  @override
  String mainGetLocalOption({required String key, dynamic hint}) => '';
  @override
  String mainGetOptionSync({required String key, dynamic hint}) => '';
  @override
  Future<String> mainGetLangs({dynamic hint}) async => '[["en","English"]]';
  @override
  Future<String> mainGetCommon({required String key, dynamic hint}) async => 'true';
  @override
  Future<bool> mainSupportRemoveWallpaper({dynamic hint}) async => false;
  @override
  Future<String> mainHandleWaylandScreencastRestoreToken(
      {required String key, required String value, dynamic hint}) async => '';
  @override
  String mainVideoSaveDirectory({required bool root, dynamic hint}) => Directory.systemTemp.path;
}

void main() {
  late _Binding binding;
  setUp(() {
    binding = _Binding();
    platformFFI.setBindingForTesting(binding);
  });

  testWidgets('shared audio switches sources and refreshes apps on reopening', (tester) async {
    await tester.pumpWidget(const MaterialApp(home: Scaffold(body: SharedAudioMenu())));
    await tester.tap(find.text('Shared audio'));
    await tester.pumpAndSettle();
    expect(find.text('All connected viewers'), findsOneWidget);
    expect(find.text('browser.exe (11)'), findsOneWidget);
    await tester.tap(find.text('game.exe (22)'));
    await tester.pumpAndSettle();
    expect(binding.current, game);

    binding.sources = [game, 'Application: new-app.exe [33:300]'];
    await tester.tap(find.text('Shared audio'));
    await tester.pumpAndSettle();
    expect(find.text('new-app.exe (33)'), findsOneWidget);
    expect(find.text('browser.exe (11)'), findsNothing);
    await tester.tap(find.text('System Sound'));
    await tester.pumpAndSettle();
    expect(binding.current, isEmpty);
  });

  testWidgets('shared audio is unavailable while a voice call owns the source', (tester) async {
    await tester.pumpWidget(const MaterialApp(
        home: Scaffold(body: SharedAudioMenu(enabled: false))));
    await tester.tap(find.text('Shared audio'), warnIfMissed: false);
    await tester.pumpAndSettle();
    expect(find.text('All connected viewers'), findsNothing);
    expect(binding.current, browser);
  });

  testWidgets('General settings renders the application audio dropdown', (tester) async {
    Get.put<RxBool>(false.obs, tag: 'stop-service');
    addTearDown(() => Get.reset());
    tester.view.physicalSize = const Size(1000, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    try {
      await tester.pumpWidget(MaterialApp(
        theme: MyTheme.lightTheme,
        home: DesktopSettingPage(initialTabkey: SettingsTabKey.general),
      ));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(find.text('Theme'), findsOneWidget);
      expect(find.text('Audio Input Device'), findsOneWidget);
      expect(find.text('browser.exe (11)'), findsOneWidget);
    } finally {
      await tester.pumpWidget(const SizedBox.shrink());
    }
  }, skip: !Platform.isWindows);
}
