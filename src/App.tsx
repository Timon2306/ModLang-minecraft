import React, { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { Languages, BarChart3, Settings, BookOpen, Cpu, Sparkles } from 'lucide-react';
import { McTabs, TabItem } from './components/common/McTabs';
import { TranslateScreen } from './components/screens/TranslateScreen';
import { AnalysisScreen } from './components/screens/AnalysisScreen';
import { SettingsScreen } from './components/screens/SettingsScreen';
import { GlossaryScreen } from './components/screens/GlossaryScreen';
import { LocalModelsScreen } from './components/screens/LocalModelsScreen';
import {
  AnalysisResult,
  AppConfig,
  LanguageInfo,
  LogEvent,
  ProgressEvent,
  StatusEvent,
} from './types';

export const App: React.FC = () => {
  const [activeTab, setActiveTab] = useState('translate');
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [languages, setLanguages] = useState<LanguageInfo[]>([]);
  const [isRunning, setIsRunning] = useState(false);
  const [isPaused, setIsPaused] = useState(false);
  const [isAnalyzing, setIsAnalyzing] = useState(false);
  const [analysisResult, setAnalysisResult] = useState<AnalysisResult | null>(null);
  const [logs, setLogs] = useState<LogEvent[]>([]);
  const [statusText, setStatusText] = useState('Ожидание...');
  const [progress, setProgress] = useState<ProgressEvent>({
    current: 0,
    total: 0,
    percent: 0,
    eta: 'готово',
    rate: 0,
  });

  useEffect(() => {
    // Initial Load
    loadInitialData();

    // Setup Tauri Event Listeners
    let unlistenLog: () => void;
    let unlistenProgress: () => void;
    let unlistenStatus: () => void;

    listen<LogEvent>('translation-log', (event) => {
      setLogs((prev) => [...prev, event.payload]);
    }).then((un) => (unlistenLog = un));

    listen<ProgressEvent>('translation-progress', (event) => {
      setProgress(event.payload);
    }).then((un) => (unlistenProgress = un));

    listen<StatusEvent>('translation-status', (event) => {
      setStatusText(event.payload.text);
      if (event.payload.text.includes('Готово') || event.payload.text.includes('Остановлено')) {
        setIsRunning(false);
        setIsPaused(false);
      }
    }).then((un) => (unlistenStatus = un));

    return () => {
      if (unlistenLog) unlistenLog();
      if (unlistenProgress) unlistenProgress();
      if (unlistenStatus) unlistenStatus();
    };
  }, []);

  const loadInitialData = async () => {
    try {
      const cfg = await invoke<AppConfig>('get_settings_cmd');
      setConfig(cfg);
      const langs = await invoke<LanguageInfo[]>('get_languages_cmd');
      setLanguages(langs);
    } catch (e) {
      console.error('Failed to load initial settings:', e);
    }
  };

  const handleStart = async () => {
    if (!config?.mc_dir) {
      alert('Пожалуйста, выберите папку Minecraft!');
      return;
    }
    setIsRunning(true);
    setIsPaused(false);
    setStatusText('В процессе перевода...');
    setLogs([]); // Автоматически очищаем лог от старых записей и ошибок прошлого запуска
    setProgress({ current: 0, total: 0, percent: 0, eta: 'расчёт...', rate: 0 });
    try {
      await invoke('start_translation_cmd', { config });
    } catch (e) {
      setIsRunning(false);
      setStatusText('Ошибка запуска');
      console.error(e);
    }
  };

  const handlePause = async () => {
    try {
      await invoke('pause_translation_cmd');
      setIsPaused(true);
    } catch (e) {
      console.error(e);
    }
  };

  const handleResume = async () => {
    try {
      await invoke('resume_translation_cmd');
      setIsPaused(false);
    } catch (e) {
      console.error(e);
    }
  };

  const handleStop = async () => {
    try {
      await invoke('stop_translation_cmd');
      setIsRunning(false);
      setIsPaused(false);
    } catch (e) {
      console.error(e);
    }
  };

  const handleRunAnalysis = async () => {
    if (!config?.mc_dir) {
      alert('Пожалуйста, выберите папку Minecraft!');
      return;
    }
    setIsAnalyzing(true);
    try {
      const result = await invoke<AnalysisResult>('analyze_modpack_cmd');
      setAnalysisResult(result);
    } catch (e) {
      console.error(e);
    } finally {
      setIsAnalyzing(false);
    }
  };

  useEffect(() => {
    const isMinecraft = config?.theme === 'minecraft';
    document.documentElement.dataset.theme = isMinecraft ? 'minecraft' : 'minimal';
  }, [config?.theme]);

  const handleToggleTheme = async () => {
    if (!config) return;
    const nextTheme = config.theme === 'minecraft' ? 'minimal' : 'minecraft';
    const updated = { ...config, theme: nextTheme };
    setConfig(updated);
    try {
      await invoke('save_settings_cmd', { newConfig: updated });
    } catch (e) {
      console.error(e);
    }
  };

  const isMinimal = config ? config.theme !== 'minecraft' : true;

  const tabs: TabItem[] = [
    { id: 'translate', label: isMinimal ? 'Перевод' : 'ПЕРЕВОД', icon: <Languages className="w-3.5 h-3.5 text-mc-emerald" /> },
    { id: 'local', label: isMinimal ? 'Локальный ИИ' : 'ЛОКАЛЬНЫЙ ИИ', icon: <Cpu className="w-3.5 h-3.5 text-mc-diamond" /> },
    { id: 'analysis', label: isMinimal ? 'Анализ' : 'АНАЛИЗ СБОРКИ', icon: <BarChart3 className="w-3.5 h-3.5 text-mc-gold" /> },
    { id: 'settings', label: isMinimal ? 'API' : 'API', icon: <Settings className="w-3.5 h-3.5 text-mc-diamond" /> },
    { id: 'glossary', label: isMinimal ? 'Кэш и словарь' : 'КЭШ И СЛОВАРЬ', icon: <BookOpen className="w-3.5 h-3.5 text-mc-purple" /> },
  ];

  if (!config) {
    return (
      <div className="flex items-center justify-center h-screen bg-mc-bg text-mc-gold font-pixel text-lg">
        Загрузка ModLang...
      </div>
    );
  }

  return (
    <div className="relative flex flex-col h-screen p-4 bg-mc-bg text-mc-text overflow-hidden select-none">
      {isMinimal && (
        <div className="aurora-bg" aria-hidden="true">
          <div className="aurora-orb aurora-orb-1" />
          <div className="aurora-orb aurora-orb-2" />
          <div className="aurora-orb aurora-orb-3" />
        </div>
      )}

      {/* Top Header Bar */}
      <header className="relative z-10 flex items-center justify-between gap-3 pb-3 mb-1 border-b border-mc-borderDark">
        <div className="flex items-center gap-2 min-w-[140px]">
          <button
            onClick={handleToggleTheme}
            title="Переключить стиль интерфейса"
            className="mc-btn px-2.5 py-1.5 text-[11px] flex items-center gap-1.5 text-zinc-300 hover:text-white"
          >
            <Sparkles className="w-3.5 h-3.5 text-mc-diamond" />
            <span>{isMinimal ? 'Минимализм' : 'Minecraft'}</span>
          </button>
        </div>

        {/* Navigation Tabs (Centered and Rock-Solid) */}
        <div className="flex justify-center flex-1">
          <McTabs tabs={tabs} activeTab={activeTab} onChange={setActiveTab} />
        </div>

        {/* Live Status Pill (Fixed Width on the right) */}
        <div className="flex justify-end">
          <div className="flex items-center gap-2 font-mono text-xs mc-slot px-3 py-1.5 w-52 justify-start overflow-hidden">
            <div
              className={`w-2 h-2 rounded-full flex-shrink-0 ${
                isRunning ? (isPaused ? 'bg-amber-400 animate-pulse' : 'bg-emerald-400 animate-ping') : 'bg-zinc-600'
              }`}
            />
            <span className="text-zinc-300 font-medium truncate" title={statusText}>{statusText}</span>
          </div>
        </div>
      </header>

      {/* Main Content Body */}
      <main className="relative z-10 flex-1 overflow-hidden pt-2">
        {activeTab === 'translate' && (
          <TranslateScreen
            config={config}
            languages={languages}
            isRunning={isRunning}
            isPaused={isPaused}
            progress={progress}
            logs={logs}
            onConfigChange={setConfig}
            onStart={handleStart}
            onPause={handlePause}
            onResume={handleResume}
            onStop={handleStop}
            onClearLogs={() => setLogs([])}
            onGoToAnalysis={() => {
              setActiveTab('analysis');
              handleRunAnalysis();
            }}
            onGoToLocalModels={() => setActiveTab('local')}
          />
        )}

        {activeTab === 'local' && (
          <LocalModelsScreen
            config={config}
            onConfigChange={setConfig}
            onUseLocalEngine={() => setActiveTab('translate')}
          />
        )}

        {activeTab === 'analysis' && (
          <AnalysisScreen
            analysis={analysisResult}
            isAnalyzing={isAnalyzing}
            onRefresh={handleRunAnalysis}
          />
        )}

        {activeTab === 'settings' && (
          <SettingsScreen config={config} onConfigChange={setConfig} />
        )}

        {activeTab === 'glossary' && <GlossaryScreen />}
      </main>
    </div>
  );
};
export default App;
