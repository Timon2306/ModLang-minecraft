import React, { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import {
  Download,
  FolderOpen,
  Gauge,
  Pause,
  Play,
  Square,
  Trash2,
  Check,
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
      ? `Удалить недокачанный файл «${name}»?`
      : `Удалить модель «${name}» с диска?`;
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
    if (!window.confirm(`Удалить llama-server (${backend.toUpperCase()})?`)) return;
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

  if (!overview) {
    return (
      <div className="mc-panel p-8 text-center text-sm text-mc-textMuted">
        Определение оборудования...
      </div>
    );
  }

  const hw = overview.hardware;
  const runtimeReady =
    overview.active_backend === 'cpu' ? overview.cpu_installed : overview.vulkan_installed;
  const isDownloadingAny =
    overview.is_downloading ||
    (busyAction !== '' && busyAction !== 'server-start' && busyAction !== 'speed-test');

  return (
    <div className="flex flex-col gap-3 h-[calc(100vh-116px)] overflow-y-auto pr-1">
      {/* Compact single hardware + runtime panel */}
      <div className="mc-panel px-4 py-3 flex flex-col gap-3">
        <div className="flex items-center justify-between gap-4 flex-wrap text-xs">
          <div className="flex items-center gap-4 text-zinc-400 flex-wrap">
            <span>
              <strong className="text-zinc-200 font-medium">{hw.gpu_name}</strong>
              {hw.vram_gb > 0 && <span className="text-zinc-500"> · {hw.vram_gb.toFixed(1)} ГБ VRAM</span>}
            </span>
            <span className="text-zinc-700">|</span>
            <span>
              <strong className="text-zinc-200 font-medium">{hw.ram_total_gb.toFixed(1)} ГБ</strong>
              <span className="text-zinc-500"> RAM ({hw.ram_free_gb.toFixed(1)} своб.)</span>
            </span>
            <span className="text-zinc-700">|</span>
            <span className="text-zinc-400 truncate max-w-[260px]" title={hw.cpu_name}>
              {hw.cpu_cores}C / {hw.cpu_threads}T
            </span>
          </div>

          <div className="flex items-center gap-2 text-xs text-zinc-400">
            <span className={runtimeReady ? 'status-dot-ok' : 'status-dot-warn'} />
            <span>
              llama-server:{' '}
              <strong className="text-zinc-200 font-medium">
                {runtimeReady ? overview.active_backend.toUpperCase() : 'не установлен'}
              </strong>
            </span>
          </div>
        </div>

        <div className="flex items-end gap-2.5 flex-wrap border-t border-mc-borderDark pt-3">
          <div className="w-44">
            <McSelect
              label="Бэкенд"
              value={config.local_backend}
              onChange={(e) => saveConfig({ ...config, local_backend: e.target.value })}
              options={[
                { value: 'auto', label: `Авто (${hw.recommended_backend.toUpperCase()})` },
                { value: 'vulkan', label: 'Vulkan (GPU)' },
                { value: 'cpu', label: 'CPU' },
              ]}
            />
          </div>
          <div className="w-36">
            <McSelect
              label="Слоты"
              value={String(config.local_parallel || 4)}
              onChange={(e) =>
                saveConfig({ ...config, local_parallel: parseInt(e.target.value) || 4 })
              }
              options={[
                { value: '1', label: '1 поток' },
                { value: '2', label: '2 потока' },
                { value: '4', label: '4 потока' },
                { value: '6', label: '6 потоков' },
              ]}
            />
          </div>

          <div className="flex items-center gap-2 flex-1 justify-end flex-wrap">
            {!overview.vulkan_installed && (
              <McButton
                size="sm"
                variant="green"
                disabled={isDownloadingAny}
                onClick={() => handleDownloadRuntime('vulkan')}
                icon={<Download className="w-3.5 h-3.5" />}
              >
                Установить Vulkan · 30 МБ
              </McButton>
            )}
            {!overview.cpu_installed && (
              <McButton
                size="sm"
                variant="gray"
                disabled={isDownloadingAny}
                onClick={() => handleDownloadRuntime('cpu')}
                icon={<Download className="w-3.5 h-3.5" />}
              >
                CPU · 27 МБ
              </McButton>
            )}
            {overview.server.running ? (
              <McButton
                size="sm"
                variant="red"
                onClick={handleStopServer}
                icon={<Square className="w-3.5 h-3.5" />}
              >
                Остановить ({overview.server.model_name})
              </McButton>
            ) : (
              runtimeReady && (
                <McButton
                  size="sm"
                  variant="gold"
                  disabled={busyAction === 'server-start'}
                  onClick={() => handleStartServer()}
                  icon={<Play className="w-3.5 h-3.5" />}
                >
                  {busyAction === 'server-start' ? 'Запуск...' : 'Запустить'}
                </McButton>
              )
            )}
            <McButton
              size="sm"
              variant="gray"
              onClick={() => invoke('open_local_models_folder_cmd')}
              icon={<FolderOpen className="w-3.5 h-3.5" />}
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

      {/* Download progress bar (flat, quiet) */}
      {downloadProg &&
        (downloadProg.status === 'downloading' || downloadProg.status === 'extracting') && (
          <div className="mc-panel px-4 py-3 flex flex-col gap-2">
            <div className="flex items-center justify-between text-xs gap-4">
              <div className="flex items-center gap-2 min-w-0">
                <RefreshCw className="w-3.5 h-3.5 text-zinc-400 animate-spin flex-shrink-0" />
                <span className="text-zinc-100 font-medium">{downloadProg.label}</span>
                <span className="text-zinc-500 truncate">{downloadProg.message}</span>
              </div>
              <div className="flex items-center gap-3 flex-shrink-0">
                <span className="text-zinc-200 font-medium tabular-nums">
                  {downloadProg.percent.toFixed(1)}%
                </span>
                {downloadProg.eta && <span className="text-zinc-500">{downloadProg.eta}</span>}
                <McButton
                  size="sm"
                  variant="gray"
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

      {/* Error banner */}
      {errorMsg && (
        <div className="mc-panel px-4 py-2.5 border-rose-500/30 text-xs text-rose-300 flex justify-between items-center gap-2">
          <span>{errorMsg}</span>
          <button
            onClick={() => setErrorMsg('')}
            className="text-zinc-500 hover:text-zinc-200 cursor-pointer px-1"
          >
            ✕
          </button>
        </div>
      )}

      {/* Models list container */}
      <div className="mc-panel overflow-hidden flex flex-col">
        <div className="minimal-header-bar px-4 py-2.5 border-b border-mc-borderDark flex items-center justify-between gap-3 flex-wrap">
          <div className="flex items-center gap-3">
            <span className="text-xs font-semibold text-zinc-200">Модели</span>
            {overview.total_models_size_bytes > 0 && (
              <span className="text-xs text-zinc-500 tabular-nums">
                Занято {(overview.total_models_size_bytes / 1_073_741_824).toFixed(2)} ГБ
              </span>
            )}
          </div>
          <div className="flex items-center gap-4">
            <McCheckbox
              label="Держать в памяти после перевода"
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

        <div className="divide-y divide-[#1f1f24]">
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
                className="px-4 py-3 flex items-center justify-between gap-4 hover:bg-white/[0.02] transition-colors"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2.5 flex-wrap">
                    <span
                      className={
                        isSelected
                          ? 'status-dot-ok'
                          : item.downloaded
                          ? 'status-dot-idle'
                          : 'w-1.5 h-1.5 rounded-full bg-zinc-800 flex-shrink-0'
                      }
                    />
                    <span className="text-sm font-medium text-zinc-100">{preset.name}</span>
                    <span className="text-[11px] text-zinc-500">
                      {preset.is_moe
                        ? `MoE ${preset.active_params}/${preset.total_params}`
                        : preset.architecture}{' '}
                      · {preset.quant}
                    </span>
                    {preset.id === 'hy-mt-1.5-7b' && (
                      <span className="text-[11px] text-zinc-400">· рекомендуется</span>
                    )}
                  </div>
                  <div className="mt-1 pl-4 flex items-center gap-3 text-xs text-zinc-500 flex-wrap">
                    <span>{preset.quality_hint}</span>
                    <span>·</span>
                    <span
                      className={
                        item.fit_status === 'too_big'
                          ? 'text-rose-400/90'
                          : item.fit_status === 'tight'
                          ? 'text-amber-400/90'
                          : 'text-zinc-400'
                      }
                    >
                      {item.fit_reason}
                    </span>
                    <span>·</span>
                    <span>{preset.speed_hint}</span>
                  </div>
                </div>

                <div className="flex items-center gap-3 flex-shrink-0">
                  <span className="text-xs text-zinc-400 tabular-nums w-16 text-right">
                    {preset.size_gb.toFixed(2)} ГБ
                  </span>

                  {item.downloaded ? (
                    <div className="flex items-center gap-1.5">
                      <McButton
                        size="sm"
                        variant={isSelected ? 'green' : 'gray'}
                        onClick={async () => {
                          await handleSelectModel(preset.id);
                          onUseLocalEngine();
                        }}
                        icon={isSelected ? <Check className="w-3.5 h-3.5" /> : undefined}
                      >
                        {isSelected ? 'Выбрана' : 'Выбрать'}
                      </McButton>
                      <McButton
                        size="sm"
                        variant="gray"
                        disabled={busyAction === 'speed-test' || !runtimeReady}
                        onClick={() => handleSpeedTest(preset.id)}
                        icon={<Gauge className="w-3.5 h-3.5" />}
                        title="Тест скорости на 5 строках"
                      >
                        Тест
                      </McButton>
                      <McButton
                        size="sm"
                        variant="red"
                        onClick={() => handleDeleteModel(preset.id, preset.name)}
                        icon={<Trash2 className="w-3.5 h-3.5" />}
                        title="Удалить с диска"
                      />
                    </div>
                  ) : (
                    <div className="flex items-center gap-1.5">
                      <McButton
                        size="sm"
                        variant={preset.id === 'hy-mt-1.5-7b' ? 'green' : 'gray'}
                        disabled={isDownloadingAny}
                        onClick={() => handleDownloadModel(preset.id)}
                        icon={<Download className="w-3.5 h-3.5" />}
                      >
                        {isThisDownloading
                          ? 'Загрузка...'
                          : partialPct
                          ? `Докачать ${partialPct}%`
                          : 'Скачать'}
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
                    </div>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      </div>

      {/* Custom GGUF row */}
      {config.local_model_id === 'custom' && config.local_custom_path && (
        <div className="mc-panel px-4 py-2.5 flex items-center justify-between text-xs gap-3">
          <div className="truncate text-zinc-400">
            Свой файл: <span className="text-zinc-200">{config.local_custom_path}</span>
          </div>
          <McButton
            size="sm"
            variant="gray"
            disabled={busyAction === 'speed-test' || !runtimeReady}
            onClick={() => handleSpeedTest('custom')}
            icon={<Gauge className="w-3.5 h-3.5" />}
          >
            Тест
          </McButton>
        </div>
      )}

      {/* Speed test output */}
      {(busyAction === 'speed-test' || speedResult) && (
        <div className="mc-panel px-4 py-3 flex flex-col gap-2.5">
          <div className="flex items-center justify-between text-xs">
            <span className="font-semibold text-zinc-200">Результат теста</span>
            {speedResult && (
              <div className="flex items-center gap-3 tabular-nums text-zinc-400">
                <span className="text-zinc-100 font-medium">
                  {speedResult.tokens_per_sec.toFixed(1)} ток/с
                </span>
                <span>{speedResult.strings_per_sec.toFixed(2)} стр/с</span>
                <span>{(speedResult.elapsed_ms / 1000).toFixed(2)} сек</span>
              </div>
            )}
          </div>

          {busyAction === 'speed-test' ? (
            <div className="text-xs text-zinc-500">Загрузка модели и прогон 5 строк...</div>
          ) : (
            speedResult && (
              <div className="divide-y divide-[#1f1f24] border border-[#242429] rounded-lg overflow-hidden">
                {speedResult.samples.map((s, idx) => (
                  <div
                    key={idx}
                    className="px-3 py-2 grid grid-cols-2 gap-3 text-xs bg-[#101013]"
                  >
                    <span className="text-zinc-500">{s.source}</span>
                    <span className="text-zinc-200">{s.translated}</span>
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
