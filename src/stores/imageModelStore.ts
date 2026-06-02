import { create } from "zustand";
import { subscribeWithSelector } from "zustand/middleware";
import { produce } from "immer";
import { listen } from "@tauri-apps/api/event";
import { commands, type ImageModelInfo } from "@/bindings";
import { toast } from "sonner";

interface DownloadProgress {
  model_id: string;
  downloaded: number;
  total: number;
  percentage: number;
}

interface ImageModelsStore {
  models: ImageModelInfo[];
  currentModel: string;
  downloadingModels: Record<string, true>;
  verifyingModels: Record<string, true>;
  downloadProgress: Record<string, DownloadProgress>;
  loading: boolean;
  error: string | null;
  initialized: boolean;

  initialize: () => Promise<void>;
  loadModels: () => Promise<void>;
  loadCurrentModel: () => Promise<void>;
  selectModel: (modelId: string) => Promise<boolean>;
  downloadModel: (modelId: string) => Promise<boolean>;
  cancelDownload: (modelId: string) => Promise<boolean>;
  deleteModel: (modelId: string) => Promise<boolean>;
  isModelDownloading: (modelId: string) => boolean;
  isModelVerifying: (modelId: string) => boolean;
  getDownloadProgress: (modelId: string) => DownloadProgress | undefined;
}

export const useImageModelStore = create<ImageModelsStore>()(
  subscribeWithSelector((set, get) => ({
    models: [],
    currentModel: "",
    downloadingModels: {},
    verifyingModels: {},
    downloadProgress: {},
    loading: true,
    error: null,
    initialized: false,

    loadModels: async () => {
      try {
        const result = await commands.getAvailableImageModels();
        if (result.status === "ok") {
          set({ models: result.data, error: null });
          set(
            produce((state) => {
              result.data
                .filter((m) => m.is_downloading)
                .forEach((m) => {
                  state.downloadingModels[m.id] = true;
                });
            }),
          );
        } else {
          set({ error: `Failed to load image models: ${result.error}` });
        }
      } catch (err) {
        set({ error: `Failed to load image models: ${err}` });
      } finally {
        set({ loading: false });
      }
    },

    loadCurrentModel: async () => {
      try {
        const result = await commands.getCurrentImageModel();
        if (result.status === "ok") {
          set({ currentModel: result.data });
        }
      } catch (err) {
        console.error("Failed to load current image model:", err);
      }
    },

    selectModel: async (modelId: string) => {
      set({ error: null });
      const result = await commands.setActiveImageModel(modelId);
      if (result.status === "ok") {
        set({ currentModel: modelId });
        return true;
      }
      set({ error: `Failed to select image model: ${result.error}` });
      return false;
    },

    downloadModel: async (modelId: string) => {
      try {
        set({ error: null });
        set(
          produce((state) => {
            state.downloadingModels[modelId] = true;
            state.downloadProgress[modelId] = {
              model_id: modelId,
              downloaded: 0,
              total: 0,
              percentage: 0,
            };
          }),
        );
        const result = await commands.downloadImageModel(modelId);
        if (result.status !== "ok") {
          set(
            produce((state) => {
              delete state.downloadingModels[modelId];
              delete state.downloadProgress[modelId];
            }),
          );
        }
        return result.status === "ok";
      } catch {
        set(
          produce((state) => {
            delete state.downloadingModels[modelId];
            delete state.downloadProgress[modelId];
          }),
        );
        return false;
      }
    },

    cancelDownload: async (modelId: string) => {
      set({ error: null });
      const result = await commands.cancelImageDownload(modelId);
      if (result.status === "ok") {
        set(
          produce((state) => {
            delete state.downloadingModels[modelId];
            delete state.downloadProgress[modelId];
          }),
        );
        await get().loadModels();
        return true;
      }
      set({ error: `Failed to cancel download: ${result.error}` });
      return false;
    },

    deleteModel: async (modelId: string) => {
      set({ error: null });
      const result = await commands.deleteImageModel(modelId);
      if (result.status === "ok") {
        await get().loadModels();
        await get().loadCurrentModel();
        return true;
      }
      set({ error: `Failed to delete image model: ${result.error}` });
      return false;
    },

    isModelDownloading: (modelId: string) => modelId in get().downloadingModels,
    isModelVerifying: (modelId: string) => modelId in get().verifyingModels,
    getDownloadProgress: (modelId: string) => get().downloadProgress[modelId],

    initialize: async () => {
      if (get().initialized) return;
      await Promise.all([get().loadModels(), get().loadCurrentModel()]);

      listen<DownloadProgress>("image-model-download-progress", (event) => {
        const progress = event.payload;
        set(
          produce((state) => {
            state.downloadProgress[progress.model_id] = progress;
          }),
        );
      });

      listen<string>("image-model-download-complete", (event) => {
        const modelId = event.payload;
        set(
          produce((state) => {
            delete state.downloadingModels[modelId];
            delete state.verifyingModels[modelId];
            delete state.downloadProgress[modelId];
          }),
        );
        get().loadModels();
        get().loadCurrentModel();
      });

      listen<{ model_id: string; error: string }>(
        "image-model-download-failed",
        (event) => {
          const { model_id: modelId, error } = event.payload;
          set(
            produce((state) => {
              delete state.downloadingModels[modelId];
              delete state.verifyingModels[modelId];
              delete state.downloadProgress[modelId];
              state.error = error;
            }),
          );
          toast.error(error);
        },
      );

      listen<string>("image-model-verification-started", (event) => {
        set(
          produce((state) => {
            state.verifyingModels[event.payload] = true;
          }),
        );
      });

      listen<string>("image-model-download-cancelled", (event) => {
        const modelId = event.payload;
        set(
          produce((state) => {
            delete state.downloadingModels[modelId];
            delete state.verifyingModels[modelId];
            delete state.downloadProgress[modelId];
          }),
        );
      });

      listen<string>("image-model-deleted", () => {
        get().loadModels();
        get().loadCurrentModel();
      });

      set({ initialized: true });
    },
  })),
);
