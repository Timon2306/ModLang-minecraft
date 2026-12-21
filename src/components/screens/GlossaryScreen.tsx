import React, { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { open, save } from '@tauri-apps/plugin-dialog';
import { Plus, Trash2, Download, Upload, Database, Save, Check, FolderOpen } from 'lucide-react';
import { McButton } from '../common/McButton';
import { McInput } from '../common/McInput';
import { CacheInfo, ImportCacheResult } from '../../types';

export const GlossaryScreen: React.FC = () => {
  const [dictionary, setDictionary] = useState<Record<string, string>>({});
  const [newWrong, setNewWrong] = useState('');
  const [newRight, setNewRight] = useState('');
  const [cacheInfo, setCacheInfo] = useState<CacheInfo>({
    count: 0,
    file_path: '',
    file_size_mb: 0,
  });
  const [importNotice, setImportNotice] = useState<string>('');
  const [saved, setSaved] = useState(false);

  useEffect(() => {
    loadGlossary();
    loadCacheStats();
    const interval = setInterval(loadCacheStats, 2000);
    return () => clearInterval(interval);
  }, []);

  const loadGlossary = async () => {
    try {
      const dict = await invoke<Record<string, string>>('get_glossary_cmd');
      setDictionary(dict);
    } catch (e) {
      console.error(e);
    }
  };

  const loadCacheStats = async () => {
    try {
      const info = await invoke<CacheInfo>('get_cache_info_cmd');
      setCacheInfo(info);
    } catch (e) {
      console.error(e);
    }
  };

  const handleAddTerm = () => {
    if (!newWrong.trim() || !newRight.trim()) return;
    setDictionary((prev) => ({
      ...prev,
      [newWrong.trim().toLowerCase()]: newRight.trim().toLowerCase(),
    }));
    setNewWrong('');
    setNewRight('');
  };

  const handleRemoveTerm = (key: string) => {
    setDictionary((prev) => {
      const updated = { ...prev };
      delete updated[key];
      return updated;
    });
  };

  const handleSaveGlossary = async () => {
    try {
      await invoke('save_glossary_cmd', { newDict: dictionary });
      setSaved(true);
      setTimeout(() => setSaved(false), 2000);
    } catch (e) {
      console.error(e);
    }
  };

  const handleClearCache = async () => {
    if (window.confirm('Вы уверены, что хотите очистить всю базу кэша переводов?')) {
      try {
        await invoke('clear_cache_cmd');
        setImportNotice('');
        loadCacheStats();
      } catch (e) {
        console.error(e);
      }
    }
  };

  const handleExportCache = async () => {
    try {
      const path = await save({
        filters: [{ name: 'JSON', extensions: ['json'] }],
        defaultPath: 'modlang_cache_export.json',
      });
      if (path && typeof path === 'string') {
        await invoke('export_cache_cmd', { exportPath: path });
        setImportNotice('Кэш успешно экспортирован в выбранный файл.');
      }
    } catch (e) {
      setImportNotice(`Ошибка экспорта: ${String(e)}`);
    }
  };

  const handleImportCache = async () => {
    try {
      const selected = await open({
        filters: [{ name: 'JSON', extensions: ['json'] }],
        multiple: true,
        title: 'Выберите один или несколько файлов кэша JSON для объединения',
      });
      if (!selected) return;
      const paths = Array.isArray(selected) ? selected : [selected];
      if (paths.length === 0) return;

      const res = await invoke<ImportCacheResult>('import_cache_cmd', {
        importPaths: paths,
      });
      setImportNotice(
        `Объединено файлов: ${res.files_count}. Добавлено новых: ${res.added.toLocaleString()}, обновлено: ${res.updated.toLocaleString()}. Всего в базе: ${res.total_after.toLocaleString()} строк. Исходные файлы можно безопасно удалить — данные сохранены внутри ModLang.`
      );
      loadCacheStats();
    } catch (e) {
      setImportNotice(`Ошибка импорта: ${String(e)}`);
    }
  };

  return (
    <div className="grid grid-cols-12 gap-4 h-[calc(100vh-120px)] overflow-hidden">
      {/* Left: Terminology Dictionary */}
      <div className="col-span-8 flex flex-col gap-3 h-full overflow-hidden">
        <div className="mc-panel p-3 flex justify-between items-center flex-shrink-0">
          <div>
            <h2 className="text-xs font-pixel text-mc-gold uppercase font-bold">Словарь терминологии Minecraft</h2>
            <p className="text-xs text-mc-textMuted font-mono">Автоматическая замена машинных ошибок на каноничные термины</p>
          </div>
          <McButton
            variant="green"
            size="sm"
            onClick={handleSaveGlossary}
            icon={saved ? <Check className="w-3.5 h-3.5" /> : <Save className="w-3.5 h-3.5" />}
          >
            {saved ? 'СОХРАНЕНО' : 'СОХРАНИТЬ СЛОВАРЬ'}
          </McButton>
        </div>

        {/* Add New Term Input Bar */}
        <div className="mc-panel p-3 flex gap-2 items-end flex-shrink-0">
          <div className="flex-1">
            <McInput
              label="Ошибочное слово / термин"
              placeholder="полуслой"
              value={newWrong}
              onChange={(e) => setNewWrong(e.target.value)}
            />
          </div>
          <div className="text-mc-textMuted font-pixel text-lg pb-1.5">➔</div>
          <div className="flex-1">
            <McInput
              label="Правильный перевод"
              placeholder="плита"
              value={newRight}
              onChange={(e) => setNewRight(e.target.value)}
            />
          </div>
          <McButton
            variant="gold"
            size="md"
            onClick={handleAddTerm}
            icon={<Plus className="w-4 h-4" />}
          >
            Добавить
          </McButton>
        </div>

        {/* Terminology Table */}
        <div className="mc-panel flex-1 overflow-hidden flex flex-col">
          <div className="minimal-header-bar grid grid-cols-12 px-4 py-2 bg-[#141418] border-b border-mc-borderDark text-xs font-pixel text-mc-gold">
            <div className="col-span-5">Оригинальное / ошибочное слово</div>
            <div className="col-span-1 text-center">➔</div>
            <div className="col-span-5">Каноничная замена</div>
            <div className="col-span-1 text-right">Удалить</div>
          </div>

          <div className="overflow-y-auto flex-1 p-2 space-y-1">
            {Object.entries(dictionary).length === 0 ? (
              <div className="text-center py-12 text-zinc-600 font-pixel">
                Словарь пуст. Добавьте термины выше.
              </div>
            ) : (
              Object.entries(dictionary).map(([wrong, right]) => (
                <div
                  key={wrong}
                  className="grid grid-cols-12 items-center px-3 py-1.5 mc-slot text-xs font-mono"
                >
                  <div className="col-span-5 text-mc-redstone font-medium">{wrong}</div>
                  <div className="col-span-1 text-center text-zinc-600">➔</div>
                  <div className="col-span-5 text-mc-emerald font-medium">{right}</div>
                  <div className="col-span-1 text-right">
                    <button
                      onClick={() => handleRemoveTerm(wrong)}
                      className="text-zinc-500 hover:text-mc-redstone p-1 transition-colors"
                      title="Удалить"
                    >
                      <Trash2 className="w-3.5 h-3.5 ml-auto" />
                    </button>
                  </div>
                </div>
              ))
            )}
          </div>
        </div>
      </div>

      {/* Right: Translation Cache Manager */}
      <div className="col-span-4 flex flex-col gap-3 h-full overflow-y-auto">
        <div className="mc-panel p-4 flex flex-col gap-3.5">
          <div className="flex items-center justify-between border-b border-mc-borderDark pb-2">
            <div className="flex items-center gap-2">
              <Database className="w-4 h-4 text-mc-emerald" />
              <h2 className="text-xs font-pixel text-mc-emerald uppercase font-bold">База кэша переводов</h2>
            </div>
            <button
              onClick={() => invoke('open_cache_folder_cmd')}
              className="text-[11px] font-mono text-mc-diamond hover:underline flex items-center gap-1 cursor-pointer"
              title={cacheInfo.file_path}
            >
              <FolderOpen className="w-3 h-3" /> Папка
            </button>
          </div>

          <div className="mc-slot p-4 flex flex-col items-center justify-center gap-1 text-center">
            <span className="text-2xl font-bold font-mono text-mc-emerald">
              {cacheInfo.count.toLocaleString()}
            </span>
            <span className="text-xs text-mc-textMuted font-pixel">ЗАКЭШИРОВАНО СТРОК</span>
            <span className="text-[11px] text-zinc-500 font-mono">
              {cacheInfo.file_size_mb.toFixed(2)} МБ · постоянное хранилище
            </span>
          </div>

          <p className="text-xs text-zinc-400 font-mono leading-relaxed">
            Импортированные файлы автоматически <strong>объединяются</strong> в одну общую базу внутри папки данных ModLang (с авто-бэкапом). После импорта исходные JSON-файлы можно удалять — кэш не пропадёт.
          </p>

          {importNotice && (
            <div className="mc-slot p-2.5 text-[11px] font-mono text-mc-emerald border border-emerald-500/30 leading-relaxed">
              {importNotice}
            </div>
          )}

          <div className="flex flex-col gap-2 pt-1">
            <McButton
              variant="green"
              size="sm"
              onClick={handleImportCache}
              icon={<Upload className="w-3.5 h-3.5" />}
            >
              Импорт и объединение JSON (1+ файлов)
            </McButton>
            <McButton
              variant="gray"
              size="sm"
              onClick={handleExportCache}
              icon={<Download className="w-3.5 h-3.5" />}
            >
              Экспорт всей базы в JSON
            </McButton>
            <div className="pt-2 border-t border-mc-borderDark">
              <McButton
                variant="red"
                size="sm"
                className="w-full"
                onClick={handleClearCache}
                icon={<Trash2 className="w-3.5 h-3.5" />}
              >
                Очистить базу кэша
              </McButton>
            </div>
          </div>

          {cacheInfo.file_path && (
            <div
              className="text-[10px] font-mono text-zinc-500 truncate pt-1"
              title={cacheInfo.file_path}
            >
              Хранится: {cacheInfo.file_path}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
