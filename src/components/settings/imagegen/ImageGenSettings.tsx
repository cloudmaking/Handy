import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { open } from "@tauri-apps/plugin-dialog";
import { Download, Trash2, Check, X, Loader2, FolderOpen } from "lucide-react";
import { ShortcutInput } from "../ShortcutInput";
import { SettingsGroup } from "../../ui/SettingsGroup";
import { ToggleSwitch } from "../../ui/ToggleSwitch";
import { Button } from "../../ui/Button";
import { PathDisplay } from "../../ui/PathDisplay";
import { useSettings } from "../../../hooks/useSettings";
import { useImageModelStore } from "@/stores/imageModelStore";
import { commands, type ImageModelInfo } from "@/bindings";

/** Render a small labelled meter (0..1) for a model stat. */
const StatBar: React.FC<{ label: string; value: number }> = ({
  label,
  value,
}) => (
  <div className="flex items-center gap-2">
    <span className="text-[10px] uppercase tracking-wide text-mid-gray w-14">
      {label}
    </span>
    <div className="flex-1 h-1.5 bg-mid-gray/20 rounded-full overflow-hidden">
      <div
        className="h-full bg-logo-primary rounded-full"
        style={{ width: `${Math.round(value * 100)}%` }}
      />
    </div>
  </div>
);

const formatSize = (mb: number): string =>
  mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${mb} MB`;

const ImageModelCard: React.FC<{ model: ImageModelInfo }> = ({ model }) => {
  const { t } = useTranslation();
  const {
    currentModel,
    selectModel,
    downloadModel,
    cancelDownload,
    deleteModel,
    isModelDownloading,
    isModelVerifying,
    getDownloadProgress,
  } = useImageModelStore();

  const isActive = currentModel === model.id;
  const downloading = isModelDownloading(model.id);
  const verifying = isModelVerifying(model.id);
  const progress = getDownloadProgress(model.id);
  const pct = progress?.percentage ?? 0;

  return (
    <div className="p-4 space-y-3">
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <h3 className="font-medium text-sm">{model.name}</h3>
            {model.is_recommended && (
              <span className="text-[10px] px-1.5 py-0.5 rounded bg-logo-primary/20 text-logo-primary">
                {t("settings.imageGen.recommended")}
              </span>
            )}
            {isActive && (
              <span className="text-[10px] px-1.5 py-0.5 rounded bg-green-500/20 text-green-500">
                {t("settings.imageGen.active")}
              </span>
            )}
          </div>
          <p className="text-xs text-mid-gray mt-1">{model.description}</p>
        </div>
        <div className="shrink-0 text-right">
          <div className="text-xs font-mono">{formatSize(model.size_mb)}</div>
          <div className="text-[10px] text-mid-gray">
            {t("settings.imageGen.ramHint", { gb: model.recommended_ram_gb })}
          </div>
        </div>
      </div>

      <div className="grid grid-cols-2 gap-x-4 gap-y-1">
        <StatBar
          label={t("settings.imageGen.quality")}
          value={model.quality_score}
        />
        <StatBar
          label={t("settings.imageGen.speed")}
          value={model.speed_score}
        />
      </div>

      {downloading && (
        <div className="space-y-1">
          <div className="h-1.5 bg-mid-gray/20 rounded-full overflow-hidden">
            <div
              className="h-full bg-logo-primary rounded-full transition-all"
              style={{ width: `${pct}%` }}
            />
          </div>
          <div className="text-[10px] text-mid-gray">
            {verifying
              ? t("settings.imageGen.verifying")
              : t("settings.imageGen.downloadingPct", { pct: Math.round(pct) })}
          </div>
        </div>
      )}

      <div className="flex items-center gap-2">
        {model.is_downloaded ? (
          <>
            <Button
              variant={isActive ? "secondary" : "primary-soft"}
              size="sm"
              disabled={isActive}
              onClick={() => selectModel(model.id)}
            >
              {isActive ? (
                <span className="flex items-center gap-1">
                  <Check size={12} /> {t("settings.imageGen.selected")}
                </span>
              ) : (
                t("settings.imageGen.useModel")
              )}
            </Button>
            <Button
              variant="danger-ghost"
              size="sm"
              onClick={() => deleteModel(model.id)}
            >
              <span className="flex items-center gap-1">
                <Trash2 size={12} /> {t("common.delete")}
              </span>
            </Button>
          </>
        ) : downloading ? (
          <Button
            variant="secondary"
            size="sm"
            onClick={() => cancelDownload(model.id)}
          >
            <span className="flex items-center gap-1">
              <X size={12} /> {t("common.cancel")}
            </span>
          </Button>
        ) : (
          <Button
            variant="primary-soft"
            size="sm"
            onClick={() => downloadModel(model.id)}
          >
            <span className="flex items-center gap-1">
              <Download size={12} /> {t("settings.imageGen.download")}
            </span>
          </Button>
        )}
        {verifying && !downloading && (
          <Loader2 size={14} className="animate-spin text-mid-gray" />
        )}
      </div>
    </div>
  );
};

export const ImageGenSettings: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting, refreshSettings } = useSettings();
  const { models, loading, initialize } = useImageModelStore();
  const [modelsDir, setModelsDir] = useState("");

  useEffect(() => {
    initialize();
    commands.getImageModelsDir().then((res) => {
      if (res.status === "ok") setModelsDir(res.data);
    });
  }, [initialize]);

  const autoPaste = getSetting("image_auto_paste") ?? true;
  const saveToFolder = getSetting("image_save_to_folder") ?? true;
  const copyToClipboard = getSetting("image_copy_to_clipboard") ?? false;
  const outputDir = getSetting("image_output_dir") ?? null;

  const chooseFolder = async () => {
    const selected = await open({ directory: true, multiple: false });
    if (typeof selected === "string") {
      await commands.setImageOutputDir(selected);
      await refreshSettings();
    }
  };

  const resetFolder = async () => {
    await commands.setImageOutputDir(null);
    await refreshSettings();
  };

  return (
    <div className="max-w-3xl w-full mx-auto space-y-6">
      <SettingsGroup
        title={t("settings.imageGen.title")}
        description={t("settings.imageGen.subtitle")}
      >
        <ShortcutInput shortcutId="generate_image" grouped={true} />
      </SettingsGroup>

      <SettingsGroup title={t("settings.imageGen.modelsTitle")}>
        <div className="divide-y divide-mid-gray/20">
          {loading ? (
            <div className="p-4 text-sm text-mid-gray">
              {t("settings.imageGen.loadingModels")}
            </div>
          ) : (
            models.map((model) => (
              <ImageModelCard key={model.id} model={model} />
            ))
          )}
        </div>
        <div className="p-4 space-y-2 border-t border-mid-gray/20">
          <div className="text-xs text-mid-gray">
            {t("settings.imageGen.modelsFolder")}
          </div>
          <PathDisplay
            path={modelsDir}
            onOpen={() => commands.openImageModelsDir()}
          />
        </div>
      </SettingsGroup>

      <SettingsGroup title={t("settings.imageGen.outputTitle")}>
        <div className="p-4 space-y-2">
          <div className="text-xs text-mid-gray">
            {t("settings.imageGen.outputFolder")}
          </div>
          <div className="flex items-center gap-2">
            <div className="flex-1 min-w-0 px-2 py-2 bg-mid-gray/10 border border-mid-gray/80 rounded-lg text-xs font-mono break-all select-text">
              {outputDir || t("settings.imageGen.defaultFolder")}
            </div>
            <Button variant="secondary" size="sm" onClick={chooseFolder}>
              <span className="flex items-center gap-1">
                <FolderOpen size={12} /> {t("settings.imageGen.choose")}
              </span>
            </Button>
            {outputDir && (
              <Button variant="ghost" size="sm" onClick={resetFolder}>
                {t("common.reset")}
              </Button>
            )}
          </div>
        </div>
        <ToggleSwitch
          grouped
          label={t("settings.imageGen.saveToFolder")}
          description={t("settings.imageGen.saveToFolderDesc")}
          checked={saveToFolder}
          onChange={async (v) => {
            await commands.setImageSaveToFolder(v);
            await refreshSettings();
          }}
        />
        <ToggleSwitch
          grouped
          label={t("settings.imageGen.autoPaste")}
          description={t("settings.imageGen.autoPasteDesc")}
          checked={autoPaste}
          onChange={async (v) => {
            await commands.setImageAutoPaste(v);
            await refreshSettings();
          }}
        />
        <ToggleSwitch
          grouped
          label={t("settings.imageGen.copyToClipboard")}
          description={t("settings.imageGen.copyToClipboardDesc")}
          checked={copyToClipboard}
          onChange={async (v) => {
            await commands.setImageCopyToClipboard(v);
            await refreshSettings();
          }}
        />
      </SettingsGroup>
    </div>
  );
};
