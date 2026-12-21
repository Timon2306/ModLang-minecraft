import React, { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import {
  Cpu,
  Download,
  FolderOpen,
  Gauge,
  HardDrive,
  Pause,
  Play,
  Square,
  Trash2,
  CheckCircle2,
  Sparkles,
  Zap,
  RefreshCw,
} from 'lucide-react';
import { McButton } from '../common/McButton';
import { McCheckbox } from '../common/McCheckbox';
import { McSelect } from '../common/McSelect';
import {
  AppConfig,
  LocalDownloadProgress,
  LocalLlmOverview,
  SpeedTestResult,
} from '../../types';

interface LocalModelsScreenProps {
  config: AppConfig;
  onConfigChange: (config: AppConfig) => void;
  onUseLocalEngine: () => void;
}

export const LocalModelsScreen: React.FC<LocalModelsScreenProps> = ({
  config,
  onConfigChange,
  onUseLocalEngine,
}) => {
  const [overview, setOverview] = useState<LocalLlmOverview | null>(null);
  const [downloadProg, setDownloadProg] = useState<LocalDownloadProgress | null>(null);
  const [errorMsg, setErrorMsg] = useState<string>('');
  const [busyAction, setBusyAction] = useState<string>('');
  const [speedResult, setSpeedResult] = useState<SpeedTestResult | null>(null);

  const loadOverview = async () => {
    try {
      const data = await invoke<LocalLlmOverview>('get_local_llm_overview_cmd');
      setOverview(data);
    } catch (e) {
      console.error(e);
    }
  };

  useEffect(() => {
    loadOverview();
    let unlisten: (() => void) | undefined;
    listen<LocalDownloadProgress>('local-llm-download-progress', (ev) => {
      setDownloadProg(ev.payload);
      if (
        ev.payload.status === 'done' ||
        ev.payload.status === 'cancelled' ||
        ev.payload.status === 'error'
      ) {
        if (ev.payload.status === 'error') {
          setErrorMsg(ev.payload.message);
        }
        loadOverview();
      }
    }).then((un) => (unlisten = un));

    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  const saveConfig = async (updated: AppConfig) => {
    onConfigChange(updated);
    try {
      await invoke('save_settings_cmd', { newConfig: updated });
      await loadOverview();
    } catch (e) {
      console.error(e);
    }
  };

  const handleDownloadRuntime = async (backend: 'vulkan' | 'cpu') => {
    setErrorMsg('');
    setBusyAction(`runtime:${backend}`);
    try {
      await invoke('download_local_runtime_cmd', { backend });
      await loadOverview();
    } catch (e) {
      const msg = String(e);
      if (!msg.includes('отменена')) setErrorMsg(msg);
    } finally {
      setBusyAction('');
      await loadOverview();
    }
  };

  const handleDownloadModel = async (presetId: string) => {
    setErrorMsg('');
    setBusyAction(presetId);
    try {
      await invoke('download_local_model_cmd', { presetId });
      await loadOverview();
    } catch (e) {
      const msg = String(e);
      if (!msg.includes('отменена')) setErrorMsg(msg);
    } finally {
      setBusyAction('');
      await loadOverview();
    }
  };

  const handleCancelDownload = async () => {
    try {
      await invoke('cancel_local_download_cmd');
    } catch (e) {
      console.error(e);
    }
  };

  const handleDeleteModel = async (presetId: string, name: string, isPartial = false) => {
    const prompt = isPartial
      ? `Удалить недокачанный файл модели «${name}»?`
      : `Удалить локальную модель «${name}» с диска?`;
    if (!window.confirm(prompt)) return;
    setErrorMsg('');
    try {
      await invoke('delete_local_model_cmd', { presetId });
      await loadOverview();
    } catch (e) {
      setErrorMsg(String(e));
    }
  };

  const handleDeleteRuntime = async (backend: 'vulkan' | 'cpu') => {
    if (!window.confirm(`Удалить движок llama-server (${backend.toUpperCase()}) с диска?`)) return;
    setErrorMsg('');
    try {
      await invoke('delete_local_runtime_cmd', { backend });
      await loadOverview();
    } catch (e) {
      setErrorMsg(String(e));
    }
  };

  const handleSelectModel = async (presetId: string) => {
    await saveConfig({ ...config, local_model_id: presetId, engine: 'local' });
  };

  const handlePickCustomGguf = async () => {
    try {
      const selected = await open({
        multiple: false,
        filters: [{ name: 'GGUF модели', extensions: ['gguf'] }],
        title: 'Выберите свой .gguf файл модели',
      });
      if (selected && typeof selected === 'string') {
        await saveConfig({
          ...config,
          local_model_id: 'custom',
          local_custom_path: selected,
          engine: 'local',
        });
      }
    } catch (e) {
      setErrorMsg(String(e));
    }
  };

  const handleStartServer = async (modelId?: string) => {
    setErrorMsg('');
    setBusyAction('server-start');
    try {
      await invoke('start_local_server_cmd', { modelId: modelId ?? config.local_model_id });
      await loadOverview();
    } catch (e) {
      setErrorMsg(String(e));
    } finally {
      setBusyAction('');
    }
  };

  const handleStopServer = async () => {
    setErrorMsg('');
    try {
      await invoke('stop_local_server_cmd');
      await loadOverview();
    } catch (e) {
      setErrorMsg(String(e));
    }
  };

  const handleSpeedTest = async (modelId?: string) => {
    setErrorMsg('');
    setSpeedResult(null);
    setBusyAction('speed-test');
    try {
      const res = await invoke<SpeedTestResult>('test_local_llm_speed_cmd', {
        modelId: modelId ?? config.local_model_id,
      });
      setSpeedResult(res);
      await loadOverview();
    } catch (e) {
      setErrorMsg(String(e));
    } finally {
      setBusyAction('');
    }
  };

  const fitBadge = (status: 'ideal' | 'tight' | 'too_big') => {
    if (status === 'ideal') {
      return 'bg-emerald-500/15 text-emerald-300 border-emerald-400/30';
    }
    if (status === 'tight') {
      return 'bg-amber-500/15 text-amber-300 border-amber-400/30';
    }
    return 'bg-rose-500/15 text-rose-300 border-rose-400/30';
  };

  if (!overview) {
    return (
      <div className="mc-panel p-8 text-center text-sm text-mc-textMuted font-mono">
        Определение видеокарты, памяти и статуса локальных моделей...
      </div>
    );
  }

  const hw = overview.hardware;
  const runtimeReady =
    overview.active_backend === 'cpu' ? overview.cpu_installed : overview.vulkan_installed;
  const isDownloadingAny = overview.is_downloading || (busyAction !== '' && busyAction !== 'server-start' && busyAction !== 'speed-test');

  return (
    <div className="flex flex-col gap-3 h-[calc(100vh-120px)] overflow-y-auto pr-1">
      {/* Top Row: Hardware + Runtime */}
      <div className="grid grid-cols-12 gap-3">
        <div className="col-span-7 mc-panel p-4 flex flex-col justify-between gap-3">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Cpu className="w-4 h-4 text-mc-diamond" />
              <span className="text-xs font-pixel text-mc-gold uppercase font-semibold">
                Конфигурация вашего ПК
              </span>
            </div>
            <span className="text-[11px] font-mono px-2 py-0.5 rounded-full bg-white/5 border border-white/10 text-mc-emerald">
              Рекомендуем: {hw.recommended_backend.toUpperCase()}
            </span>
          </div>

          <div className="grid grid-cols-3 gap-2 text-xs font-mono">
            <div className="mc-slot p-2.5">
              <div className="text-[10px] text-mc-textMuted uppercase">Видеокарта</div>
              <div className="text-zinc-100 font-medium truncate mt-0.5" title={hw.gpu_name}>
                {hw.gpu_name}
              </div>
              <div className="text-mc-diamond text-[11px] mt-0.5">
                {hw.vram_gb > 0 ? `${hw.vram_gb.toFixed(1)} ГБ VRAM` : 'CPU режим'}
              </div>
            </div>
            <div className="mc-slot p-2.5">
              <div className="text-[10px] text-mc-textMuted uppercase">Оперативная память</div>
              <div className="text-zinc-100 font-medium mt-0.5">{hw.ram_total_gb.toFixed(1)} ГБ</div>
              <div className="text-mc-emerald text-[11px] mt-0.5">
                Свободно ~{hw.ram_free_gb.toFixed(1)} ГБ
              </div>
            </div>
            <div className="mc-slot p-2.5">
              <div className="text-[10px] text-mc-textMuted uppercase">Процессор</div>
              <div className="text-zinc-100 font-medium truncate mt-0.5" title={hw.cpu_name}>
                {hw.cpu_name}
              </div>
              <div className="text-mc-textMuted text-[11px] mt-0.5">
                {hw.cpu_cores} ядер / {hw.cpu_threads} потоков
              </div>
            </div>
          </div>
        </div>

        {/* Runtime & Server Control Card */}
        <div className="col-span-5 mc-panel p-4 flex flex-col justify-between gap-2.5">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Zap className="w-4 h-4 text-mc-emerald" />
              <span className="text-xs font-pixel text-mc-gold uppercase font-semibold">
                Движок llama-server
              </span>
            </div>
            <span
              className={`text-[11px] font-mono px-2 py-0.5 rounded-full border ${
                runtimeReady
                  ? 'bg-emerald-500/15 text-emerald-300 border-emerald-400/30'
                  : 'bg-amber-500/15 text-amber-300 border-amber-400/30'
              }`}
            >
              {runtimeReady ? `Установлен (${overview.active_backend.toUpperCase()})` : 'Не установлен'}
            </span>
          </div>

          <div className="grid grid-cols-2 gap-2">
            <McSelect
              label="Бэкенд"
              value={config.local_backend}
              onChange={(e) => saveConfig({ ...config, local_backend: e.target.value })}
              options={[
                { value: 'auto', label: `Авто (${hw.recommended_backend.toUpperCase()})` },
                { value: 'vulkan', label: 'Vulkan (GPU AMD/NV/Intel)' },
                { value: 'cpu', label: 'CPU (без видеокарты)' },
              ]}
            />
            <McSelect
              label="Параллельных потоков"
              value={String(config.local_parallel || 4)}
              onChange={(e) => saveConfig({ ...config, local_parallel: parseInt(e.target.value) || 4 })}
              options={[
                { value: '1', label: '1 слот (экономия VRAM)' },
                { value: '2', label: '2 слота' },
                { value: '4', label: '4 слота (оптимально)' },
                { value: '6', label: '6 слотов (быстро)' },
              ]}
            />
          </div>

          <div className="flex gap-2 flex-wrap">
            {!overview.vulkan_installed && (
              <McButton
                size="sm"
                variant="green"
                disabled={isDownloadingAny}
                onClick={() => handleDownloadRuntime('vulkan')}
                icon={<Download className="w-3.5 h-3.5" />}
                className="flex-1"
              >
                Установить Vulkan (~30 МБ)
              </McButton>
            )}
            {!overview.cpu_installed && (
              <McButton
                size="sm"
                variant="gray"
                disabled={isDownloadingAny}
                onClick={() => handleDownloadRuntime('cpu')}
                icon={<Download className="w-3.5 h-3.5" />}
                className={!overview.vulkan_installed ? '' : 'flex-1'}
              >
                CPU (~27 МБ)
              </McButton>
            )}
            {overview.server.running ? (
              <McButton
                size="sm"
                variant="red"
                onClick={handleStopServer}
                icon={<Square className="w-3.5 h-3.5" />}
                className="flex-1"
              >
                Стоп ({overview.server.model_name})
              </McButton>
            ) : (
              runtimeReady && (
                <McButton
                  size="sm"
                  variant="gold"
                  disabled={busyAction === 'server-start'}
                  onClick={() => handleStartServer()}
                  icon={<Play className="w-3.5 h-3.5" />}
                  className="flex-1"
                >
                  {busyAction === 'server-start' ? 'Запуск...' : 'Запустить модель'}
                </McButton>
              )
            )}
            <McButton
              size="sm"
              variant="gray"
              onClick={() => invoke('open_local_models_folder_cmd')}
              icon={<FolderOpen className="w-3.5 h-3.5" />}
              title="Открыть папку моделей"
            >
              Папка
            </McButton>
            {(overview.vulkan_installed || overview.cpu_installed) && (
              <McButton
                size="sm"
                variant="red"
                onClick={() =>
                  handleDeleteRuntime(overview.vulkan_installed ? 'vulkan' : 'cpu')
                }
                icon={<Trash2 className="w-3.5 h-3.5" />}
                title="Удалить установленный llama-server"
              />
            )}
          </div>
        </div>
      </div>

      {/* Live Download Bar */}
      {downloadProg && (downloadProg.status === 'downloading' || downloadProg.status === 'extracting') && (
        <div className="mc-panel p-3.5 flex flex-col gap-2">
          <div className="flex items-center justify-between text-xs font-mono">
            <div className="flex items-center gap-2">
              <RefreshCw className="w-3.5 h-3.5 text-mc-diamond animate-spin" />
              <span className="text-zinc-100 font-medium">{downloadProg.label}</span>
              <span className="text-mc-textMuted">{downloadProg.message}</span>
            </div>
            <div className="flex items-center gap-3">
              <span className="text-mc-emerald font-semibold">{downloadProg.percent.toFixed(1)}%</span>
              {downloadProg.eta && <span className="text-mc-textMuted">{downloadProg.eta}</span>}
              <McButton
                size="sm"
                variant="red"
                onClick={handleCancelDownload}
                icon={<Pause className="w-3 h-3" />}
              >
                Пауза
              </McButton>
            </div>
          </div>
          <div className="mc-xp-track w-full">
            <div className="mc-xp-fill" style={{ width: `${downloadProg.percent}%` }} />
          </div>
        </div>
      )}

      {/* Error Banner */}
      {errorMsg && (
        <div className="mc-panel p-3 border border-rose-500/40 bg-rose-500/10 text-xs font-mono text-rose-200 flex justify-between items-center gap-2">
          <span>{errorMsg}</span>
          <button
            onClick={() => setErrorMsg('')}
            className="text-rose-300 hover:text-white cursor-pointer px-2"
          >
            ✕
          </button>
        </div>
      )}

      {/* Catalog Header */}
      <div className="flex items-center justify-between px-1">
        <div className="flex items-center gap-2">
          <HardDrive className="w-4 h-4 text-mc-purple" />
          <span className="text-xs font-pixel text-mc-gold uppercase font-semibold">
            Каталог моделей (скачивание в 1 клик, с докачкой)
          </span>
          {overview.total_models_size_bytes > 0 && (
            <span className="text-[11px] font-mono px-2 py-0.5 rounded-full bg-white/5 border border-white/10 text-mc-emerald">
              На диске: {(overview.total_models_size_bytes / 1_073_741_824).toFixed(2)} ГБ
            </span>
          )}
        </div>
        <div className="flex items-center gap-3">
          <McCheckbox
            label="Держать модель в памяти после перевода"
            checked={config.local_keep_alive}
            onChange={(v) => saveConfig({ ...config, local_keep_alive: v })}
          />
          <McButton
            size="sm"
            variant="gray"
            onClick={handlePickCustomGguf}
            icon={<FolderOpen className="w-3.5 h-3.5" />}
          >
            Свой .gguf
          </McButton>
        </div>
      </div>

      {/* Model Preset Cards */}
      <div className="grid grid-cols-2 gap-3">
        {overview.models.map((item) => {
          const { preset } = item;
          const isSelected = config.local_model_id === preset.id;
          const isThisDownloading =
            downloadProg?.target_id === preset.id &&
            (downloadProg.status === 'downloading' || downloadProg.status === 'extracting');
          const partialPct =
            item.partial_bytes > 0 && preset.size_bytes > 0
              ? ((item.partial_bytes / preset.size_bytes) * 100).toFixed(0)
              : null;

          return (
            <div
              key={preset.id}
              className={`mc-panel p-4 flex flex-col gap-2.5 transition-all ${
                isSelected ? 'ring-1 ring-sky-400/50' : ''
              }`}
            >
              <div className="flex items-start justify-between gap-2">
                <div>
                  <div className="flex items-center gap-2 flex-wrap">
                    <span className="text-sm font-semibold text-zinc-100">{preset.name}</span>
                    {preset.is_moe && (
                      <span className="text-[10px] font-mono px-1.5 py-0.5 rounded-full bg-violet-500/20 text-violet-200 border border-violet-400/30 flex items-center gap-1">
                        <Sparkles className="w-2.5 h-2.5" /> MoE {preset.active_params}/{preset.total_params}
                      </span>
                    )}
                    <span className="text-[10px] font-mono px-1.5 py-0.5 rounded-full bg-white/5 text-zinc-300 border border-white/10">
                      {preset.badge}
                    </span>
                  </div>
                  <div className="text-[11px] font-mono text-mc-textMuted mt-0.5">{preset.subtitle}</div>
                </div>
                <span className="text-xs font-mono font-semibold text-zinc-200 whitespace-nowrap">
                  {preset.size_gb.toFixed(2)} ГБ
                </span>
              </div>

              <p className="text-xs text-zinc-400 leading-relaxed">{preset.description}</p>

              <div className="flex items-center justify-between gap-2 flex-wrap text-[11px] font-mono">
                <span className={`px-2 py-0.5 rounded-full border ${fitBadge(item.fit_status)}`}>
                  {item.fit_reason}
                </span>
                <span className="text-mc-textMuted">{preset.speed_hint}</span>
              </div>

              <div className="flex items-center gap-2 pt-1 mt-auto">
                {item.downloaded ? (
                  <>
                    <McButton
                      size="sm"
                      variant={isSelected ? 'green' : 'gold'}
                      onClick={async () => {
                        await handleSelectModel(preset.id);
                        onUseLocalEngine();
                      }}
                      icon={<CheckCircle2 className="w-3.5 h-3.5" />}
                      className="flex-1"
                    >
                      {isSelected ? 'Выбрана · Перевести' : 'Выбрать для перевода'}
                    </McButton>
                    <McButton
                      size="sm"
                      variant="gray"
                      disabled={busyAction === 'speed-test' || !runtimeReady}
                      onClick={() => handleSpeedTest(preset.id)}
                      icon={<Gauge className="w-3.5 h-3.5" />}
                      title="Проверить скорость и качество на 5 игровых строках"
                    >
                      Тест
                    </McButton>
                    <McButton
                      size="sm"
                      variant="red"
                      onClick={() => handleDeleteModel(preset.id, preset.name)}
                      icon={<Trash2 className="w-3.5 h-3.5" />}
                      title="Удалить с диска"
                    >
                      Удалить
                    </McButton>
                  </>
                ) : (
                  <>
                    <McButton
                      size="sm"
                      variant={preset.is_recommended ? 'green' : 'gray'}
                      disabled={isDownloadingAny}
                      onClick={() => handleDownloadModel(preset.id)}
                      icon={<Download className="w-3.5 h-3.5" />}
                      className="flex-1"
                    >
                      {isThisDownloading
                        ? 'Скачивается...'
                        : partialPct
                        ? `Докачать (${partialPct}%)`
                        : `Скачать (${preset.size_gb.toFixed(1)} ГБ)`}
                    </McButton>
                    {partialPct && !isThisDownloading && (
                      <McButton
                        size="sm"
                        variant="red"
                        onClick={() => handleDeleteModel(preset.id, preset.name, true)}
                        icon={<Trash2 className="w-3.5 h-3.5" />}
                        title="Удалить недокачанный файл"
                      />
                    )}
                  </>
                )}
              </div>
            </div>
          );
        })}
      </div>

      {/* Custom GGUF Active Banner */}
      {config.local_model_id === 'custom' && config.local_custom_path && (
        <div className="mc-panel p-3 flex items-center justify-between text-xs font-mono">
          <div className="truncate">
            <span className="text-mc-emerald font-semibold">Свой файл: </span>
            <span className="text-zinc-300">{config.local_custom_path}</span>
          </div>
          <McButton
            size="sm"
            variant="gray"
            disabled={busyAction === 'speed-test' || !runtimeReady}
            onClick={() => handleSpeedTest('custom')}
            icon={<Gauge className="w-3.5 h-3.5" />}
          >
            Тест скорости
          </McButton>
        </div>
      )}

      {/* Speed Test Results */}
      {(busyAction === 'speed-test' || speedResult) && (
        <div className="mc-panel p-4 flex flex-col gap-3">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Gauge className="w-4 h-4 text-mc-emerald" />
              <span className="text-xs font-pixel text-mc-gold uppercase font-semibold">
                Результат теста скорости
              </span>
            </div>
            {speedResult && (
              <div className="flex items-center gap-3 text-xs font-mono">
                <span className="text-mc-diamond font-semibold">
                  {speedResult.tokens_per_sec.toFixed(1)} ток/с
                </span>
                <span className="text-mc-emerald font-semibold">
                  {speedResult.strings_per_sec.toFixed(2)} стр/с
                </span>
                <span className="text-mc-textMuted">
                  {(speedResult.elapsed_ms / 1000).toFixed(2)} сек ({speedResult.backend.toUpperCase()})
                </span>
              </div>
            )}
          </div>

          {busyAction === 'speed-test' ? (
            <div className="text-xs font-mono text-mc-textMuted">
              Загрузка модели и прогон 5 тестовых Minecraft-строк...
            </div>
          ) : (
            speedResult && (
              <div className="flex flex-col gap-1.5">
                {speedResult.samples.map((s, idx) => (
                  <div
                    key={idx}
                    className="mc-slot px-3 py-2 grid grid-cols-2 gap-3 text-xs font-mono"
                  >
                    <span className="text-zinc-400">{s.source}</span>
                    <span className="text-mc-emerald">{s.translated}</span>
                  </div>
                ))}
              </div>
            )
          )}
        </div>
      )}
    </div>
  );
};
