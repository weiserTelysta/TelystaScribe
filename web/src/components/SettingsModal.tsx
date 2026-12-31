import { appVersion } from "../lib/i18n";
import {
  BookOpen,
  HardDrive,
  ScanText,
  Network,
  Sparkles,
  Info,
  Files,
} from "lucide-react";
import { EngineSettings } from "./EngineSettings";
import { useEffect, useState } from "react";
import { check } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import {
  AlertCircle,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  DownloadCloud,
  KeyRound,
  Plus,
  RefreshCw,
  Trash2,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import { useLocale } from "../lib/i18n";
import { Select } from "./ui/Select";
import type {
  AiConfig,
  AiConfigSnapshot,
  ConnectionCheck,
  OcrConfig,
  OcrEngineKind,
  ProviderConfig,
  ProviderPreset,
  RoleTarget,
} from "../lib/types";

const makeCategories = (tr: (a: string, b: string) => string) =>
  [
    [
      "review",
      tr("阅读与校对", "Reading & review"),
      tr(
        "校对视图、翻页与键盘操作",
        "Proofreading view, page turns and shortcuts",
      ),
      BookOpen,
    ],
    [
      "studio",
      tr("排版与导出", "Layout & export"),
      tr(
        "设置排版工作台和默认导出格式",
        "Studio preferences and default export format",
      ),
      Files,
    ],
    [
      "local",
      tr("本地识别", "Local OCR"),
      tr(
        "选择默认引擎、管理模型与本地保护",
        "Select an engine, manage models and restrict network use",
      ),
      ScanText,
    ],
    [
      "remote",
      tr("网络识别", "Network OCR"),
      tr(
        "配置使用网络接口时的识别服务",
        "Configure a service for remote recognition",
      ),
      Network,
    ],
    [
      "ai",
      tr("AI 辅助", "AI assistance"),
      tr(
        "管理校对、结构分析和看图服务",
        "Proofreading, book structure and image review",
      ),
      Sparkles,
    ],
    [
      "backup",
      tr("备份与恢复", "Backup & restore"),
      tr(
        "保存整本书，也可以打开已有项目",
        "Back up a book or open an existing project",
      ),
      HardDrive,
    ],
    [
      "about",
      tr("关于与更新", "About & updates"),
      tr("查看客户端版本和检查更新", "App version and updates"),
      Info,
    ],
  ] as const;
type Category = ReturnType<typeof makeCategories>[number][0];

interface Props {
  project: import("../lib/types").ProjectDetail | null;
  openBook: (root: string) => void;
  openModal: boolean;
  onClose: () => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

export function SettingsModal({
  project,
  openBook,
  openModal,
  onClose,
  onNotify,
}: Props) {
  const { tr } = useLocale();
  const categories = makeCategories(tr);
  const [category, switchTo] = useState<Category>("review");
  const [loadError, setLoadError] = useState("");
  const [presets, setPresets] = useState<ProviderPreset[]>([]);
  const [snapshot, setSnapshot] = useState<AiConfigSnapshot | null>(null);
  const [paddleToken, setPaddleToken] = useState("");
  const [customOcrKey, setCustomOcrKey] = useState("");
  const [selectedPresetId, setSelectedPresetId] = useState("deepseek");
  const [keyInputs, setKeyInputs] = useState<Record<string, string>>({});
  const [keyStatus, setKeyStatus] = useState<
    Record<string, { ok: boolean; text: string }>
  >({});
  const [savingKeyId, setSavingKeyId] = useState<string | null>(null);
  const [checks, setChecks] = useState<Record<string, ConnectionCheck>>({});
  const [testingId, setTestingId] = useState<string | null>(null);
  const [showAdvancedRouting, setShowAdvancedRouting] = useState(false);

  const [updateStatus, setUpdateStatus] = useState<string>(
    tr("尚未检查更新", "Not checked yet"),
  );
  const [checkingUpdate, setCheckingUpdate] = useState(false);

  const showNotice = (text: string, ok = true) => {
    onNotify(text, !ok);
  };

  const load = async () => {
    setLoadError("");
    try {
      const [p, s] = await Promise.all([api.getAiPresets(), api.getAiConfig()]);
      setPresets(p);
      setSnapshot(s);
    } catch (e) {
      setLoadError(String(e));
      showNotice(String(e), false);
    }
  };

  useEffect(() => {
    if (!openModal) {
      setPaddleToken("");
      setCustomOcrKey("");
      setKeyInputs({});
      setSnapshot(null);
      switchTo("review");
    } else if (!snapshot && (category === "remote" || category === "ai"))
      void load();
  }, [openModal, category]);

  // Close settings modal on Escape
  useEffect(() => {
    if (!openModal) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [openModal, onClose]);

  if (!openModal) return null;
  const current = categories.find((x) => x[0] === category)!;
  const checkForAppUpdate = async () => {
    setCheckingUpdate(true);
    setUpdateStatus(
      tr("正在检查 GitHub Releases 最新版本…", "Checking GitHub Releases…"),
    );
    try {
      const update = await check();
      if (!update) {
        setUpdateStatus(tr("当前已是最新版本。", "Up to date."));
        return;
      }
      setUpdateStatus(
        tr(
          `发现新版本 ${update.version}，正在下载并校验签名…`,
          `Downloading and verifying ${update.version}…`,
        ),
      );
      await update.downloadAndInstall();
      setUpdateStatus(
        tr("更新已安装，正在重启应用…", "Update installed. Restarting…"),
      );
      await relaunch();
    } catch (e) {
      setUpdateStatus(tr(`检查更新失败：${e}`, `Update check failed — ${e}`));
    } finally {
      setCheckingUpdate(false);
    }
  };

  const servicePanel = (snapshot: AiConfigSnapshot) => {
    const buildConfig = (patch: Partial<AiConfig>): AiConfig => ({
      providers: patch.providers ?? snapshot.providers.map((x) => x.config),
      roles: patch.roles ?? snapshot.roles,
      ocr: patch.ocr ?? snapshot.ocr,
    });

    const saveConfigObject = async (next: AiConfig, reloadAfter = true) => {
      try {
        await api.saveAiConfig(next);
        if (reloadAfter) {
          await load();
        }
      } catch (e) {
        showNotice(String(e), false);
      }
    };

    const patchOcrLocal = (patch: Partial<OcrConfig>) => {
      setSnapshot((prev) =>
        prev ? { ...prev, ocr: { ...prev.ocr, ...patch } } : prev,
      );
    };

    const updateOcr = async (patch: Partial<OcrConfig>) => {
      const nextOcr = { ...snapshot.ocr, ...patch };
      setSnapshot((prev) => (prev ? { ...prev, ocr: nextOcr } : prev));
      await saveConfigObject(buildConfig({ ocr: nextOcr }), false);
    };

    const addProviderFromPreset = async () => {
      const preset = presets.find((p) => p.id === selectedPresetId);
      if (!preset) return;
      const id = `${preset.id}-${Date.now().toString(36).slice(-4)}`;
      const nextProvider: ProviderConfig = {
        id,
        name: preset.name,
        preset_id: preset.id,
        protocol: preset.protocol,
        base_url: preset.default_base_url,
        default_model: preset.suggested_models[0] ?? "",
        api_key_env: preset.default_env_var,
        requires_key: preset.requires_key,
      };
      const nextProviders = [
        ...snapshot.providers.map((x) => x.config),
        nextProvider,
      ];
      const nextRoles = { ...snapshot.roles };
      // Auto-bind proofread & structure if empty so adding a provider works immediately
      if (!nextRoles.proofread && nextProvider.default_model) {
        nextRoles.proofread = {
          provider_id: nextProvider.id,
          model: nextProvider.default_model,
        };
      }
      if (!nextRoles.structure && nextProvider.default_model) {
        nextRoles.structure = {
          provider_id: nextProvider.id,
          model: nextProvider.default_model,
        };
      }
      await saveConfigObject(
        buildConfig({ providers: nextProviders, roles: nextRoles }),
      );
      showNotice(tr(`已添加 ${preset.name} 配置槽。`, `Added ${preset.name}.`));
    };

    const patchProviderLocal = (
      idx: number,
      patch: Partial<ProviderConfig>,
    ) => {
      setSnapshot((prev) => {
        if (!prev) return prev;
        return {
          ...prev,
          providers: prev.providers.map((x, i) =>
            i === idx ? { ...x, config: { ...x.config, ...patch } } : x,
          ),
        };
      });
    };

    const flushProviders = async () => {
      await saveConfigObject(buildConfig({}), false);
    };

    const removeProvider = async (id: string) => {
      await api.deleteProviderKey(id).catch(() => {});
      const list = snapshot.providers
        .filter((x) => x.config.id !== id)
        .map((x) => x.config);
      const cleanRole = (r: RoleTarget | null) =>
        r && r.provider_id === id ? null : r;
      const nextOcr =
        snapshot.ocr.vision_provider_id === id
          ? { ...snapshot.ocr, vision_provider_id: null }
          : snapshot.ocr;
      await saveConfigObject(
        buildConfig({
          providers: list,
          roles: {
            proofread: cleanRole(snapshot.roles.proofread),
            structure: cleanRole(snapshot.roles.structure),
            vision: cleanRole(snapshot.roles.vision),
          },
          ocr: nextOcr,
        }),
      );
      showNotice(
        tr("已删除该服务商配置及其密钥。", "Provider and key removed."),
      );
    };

    const saveKey = async (providerId: string) => {
      const raw = keyInputs[providerId]?.trim();
      if (!raw) {
        setKeyStatus((prev) => ({
          ...prev,
          [providerId]: {
            ok: false,
            text: tr("请先粘贴 API Key。", "Paste an API key first."),
          },
        }));
        return;
      }
      setSavingKeyId(providerId);
      try {
        await api.saveProviderKey(providerId, raw);
        setKeyInputs((prev) => ({ ...prev, [providerId]: "" }));
        setKeyStatus((prev) => ({
          ...prev,
          [providerId]: {
            ok: true,
            text: tr(
              "API Key 已加密存入系统凭据库。",
              "Key saved in the system credential store.",
            ),
          },
        }));
        // Auto-bind proofread & structure roles if still unset so user can immediately start proofreading
        const prov = snapshot.providers.find(
          (p) => p.config.id === providerId,
        )?.config;
        if (
          prov &&
          prov.default_model &&
          (!snapshot.roles.proofread || !snapshot.roles.structure)
        ) {
          const nextRoles = {
            ...snapshot.roles,
            proofread: snapshot.roles.proofread ?? {
              provider_id: prov.id,
              model: prov.default_model,
            },
            structure: snapshot.roles.structure ?? {
              provider_id: prov.id,
              model: prov.default_model,
            },
          };
          await api.saveAiConfig(buildConfig({ roles: nextRoles }));
        }
        await load();
        showNotice(
          tr(
            "API Key 已加密存入系统凭据库，可直接开始 AI 校勘。",
            "Key saved. You can now start AI review.",
          ),
        );
      } catch (e) {
        const err = String(e);
        setKeyStatus((prev) => ({
          ...prev,
          [providerId]: { ok: false, text: err },
        }));
        showNotice(err, false);
      } finally {
        setSavingKeyId(null);
      }
    };

    const runTest = async (provider: ProviderConfig) => {
      setTestingId(provider.id);
      try {
        const res = await api.testAiProvider(provider);
        setChecks((prev) => ({ ...prev, [provider.id]: res }));
        showNotice(res.message, res.ok);
      } catch (e) {
        showNotice(String(e), false);
      } finally {
        setTestingId(null);
      }
    };

    const updateRole = async (
      role: "proofread" | "structure" | "vision",
      providerId: string,
      model?: string,
    ) => {
      if (!providerId) {
        await saveConfigObject(
          buildConfig({ roles: { ...snapshot.roles, [role]: null } }),
        );
        return;
      }
      const prov = snapshot.providers.find(
        (p) => p.config.id === providerId,
      )?.config;
      const chosenModel = model ?? prov?.default_model ?? "";
      await saveConfigObject(
        buildConfig({
          roles: {
            ...snapshot.roles,
            [role]: { provider_id: providerId, model: chosenModel },
          },
        }),
      );
    };

    const setDefaultProvider = async (providerId: string) => {
      const prov = snapshot.providers.find(
        (p) => p.config.id === providerId,
      )?.config;
      if (!prov) return;
      const target: RoleTarget = {
        provider_id: prov.id,
        model: prov.default_model,
      };
      await saveConfigObject(
        buildConfig({
          roles: {
            ...snapshot.roles,
            proofread: target,
            structure: target,
          },
        }),
      );
      showNotice(
        tr(
          `已切换默认 AI 为 ${prov.name}（${prov.default_model || "未填模型"}）。`,
          `Default provider changed to ${prov.name} (${prov.default_model || "no model"})`,
        ),
      );
    };

    const activeDefaultProviderId =
      snapshot.roles.proofread?.provider_id ??
      snapshot.providers[0]?.config.id ??
      "";

    return category === "remote" ? (
      <>
        {" "}
        {/* 1. Vendor-Neutral Selectable OCR Engine */}
        <section className="rounded-lg border border-[#d5dfd8] bg-white p-4">
          <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
            <span className="font-semibold text-[#173c30]">
              {tr("接口类型", "OCR service")}
            </span>
            <div className="inline-flex flex-wrap rounded border border-[#c6d4cb] bg-[#f4f7f5] p-0.5">
              {(
                [
                  ["ai_vision", tr("AI 视觉模型 OCR", "AI Vision OCR")],
                  ["custom_http", tr("自定义 HTTP OCR", "Custom HTTP OCR")],
                  [
                    "paddle_ocr",
                    tr("PaddleOCR 版面协议", "PaddleOCR Protocol"),
                  ],
                ] as [OcrEngineKind, string][]
              ).map(([kind, label]) => (
                <button
                  key={kind}
                  onClick={() => updateOcr({ engine: kind })}
                  className={`rounded px-2.5 py-1 text-xs ${
                    snapshot.ocr.engine === kind
                      ? "bg-[#1f5d4b] font-medium text-white"
                      : "text-[#456056] hover:text-[#173c30]"
                  }`}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>

          {snapshot.ocr.engine === "paddle_ocr" ? (
            <div className="space-y-2.5 rounded-md border border-[#dce6df] bg-[#fafbf9] p-3">
              <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-[#547063]">
                <span>
                  {tr(
                    "异步版面解析协议（兼容百度 AI Studio、自建 PaddleOCR Server 或第三方兼容接口，本地接口可不填 Token）",
                    "Asynchronous layout recognition with Baidu AI Studio or a compatible PaddleOCR server. Local services may allow an empty token.",
                  )}
                </span>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() =>
                      void updateOcr({
                        paddle_url:
                          "https://paddleocr.aistudio-app.com/api/v2/ocr/jobs",
                        paddle_model: "PaddleOCR-VL-1.8",
                      })
                    }
                    className="rounded border border-[#c6d4cb] bg-white px-2 py-0.5 text-[10px] hover:bg-[#edf3ee]"
                  >
                    {tr("填入 AI Studio", "Use AI Studio")}
                  </button>
                  <button
                    type="button"
                    onClick={() =>
                      void updateOcr({
                        paddle_url: "http://127.0.0.1:8080/api/v2/ocr/jobs",
                        paddle_model: "PaddleOCR-VL-1.8",
                      })
                    }
                    className="rounded border border-[#c6d4cb] bg-white px-2 py-0.5 text-[10px] hover:bg-[#edf3ee]"
                  >
                    {tr("填入本地自建", "Use local server")}
                  </button>
                  <span
                    className={`rounded-full px-2 py-0.5 ${
                      snapshot.paddle_saved
                        ? "bg-[#e3f2eb] text-[#1c5e4b]"
                        : "bg-[#f4eee3] text-[#8a5d17]"
                    }`}
                  >
                    {snapshot.paddle_saved
                      ? tr("Token 已存入凭据库", "Token saved")
                      : tr("未存 Token", "No token")}
                  </span>
                </div>
              </div>
              <div className="grid grid-cols-1 gap-2 md:grid-cols-3">
                <label className="block md:col-span-2">
                  <span className="text-[11px] text-[#547063]">
                    API Endpoint URL
                  </span>
                  <input
                    value={snapshot.ocr.paddle_url}
                    onChange={(e) =>
                      patchOcrLocal({ paddle_url: e.target.value })
                    }
                    onBlur={() => void saveConfigObject(buildConfig({}), false)}
                    placeholder={tr(
                      "https://... 或 http://127.0.0.1:8080/api/v2/ocr/jobs",
                      "https://… or http://127.0.0.1:8080/api/v2/ocr/jobs",
                    )}
                    className="mt-0.5 w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 font-mono text-[11px]"
                  />
                </label>
                <label className="block">
                  <span className="text-[11px] text-[#547063]">
                    {tr("模型名", "Model")}
                  </span>
                  <input
                    value={snapshot.ocr.paddle_model}
                    onChange={(e) =>
                      patchOcrLocal({ paddle_model: e.target.value })
                    }
                    onBlur={() => void saveConfigObject(buildConfig({}), false)}
                    placeholder="PaddleOCR-VL-1.8"
                    className="mt-0.5 w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 font-mono text-[11px]"
                  />
                </label>
              </div>
              <div className="flex gap-2">
                <input
                  type="password"
                  value={paddleToken}
                  onChange={(e) => setPaddleToken(e.target.value)}
                  onKeyDown={async (e) => {
                    if (e.key === "Enter" && paddleToken.trim()) {
                      try {
                        await api.savePaddleKey(paddleToken);
                        setPaddleToken("");
                        await load();
                        showNotice(
                          tr(
                            "OCR Access Token 已存入系统凭据库。",
                            "OCR token saved.",
                          ),
                        );
                      } catch (err) {
                        showNotice(String(err), false);
                      }
                    }
                  }}
                  placeholder={tr(
                    "粘贴 Access Token（本地免鉴权服务可留空）",
                    "Access token (optional for local services)",
                  )}
                  className="flex-1 rounded border border-[#c6d4cb] bg-white px-2.5 py-1.5"
                />
                <button
                  disabled={!paddleToken.trim()}
                  onClick={async () => {
                    try {
                      await api.savePaddleKey(paddleToken);
                      setPaddleToken("");
                      await load();
                      showNotice(
                        tr(
                          "OCR Access Token 已存入系统凭据库。",
                          "OCR token saved.",
                        ),
                      );
                    } catch (e) {
                      showNotice(String(e), false);
                    }
                  }}
                  className="rounded bg-[#1f5d4b] px-3.5 py-1.5 font-medium text-white hover:bg-[#184b3c] disabled:opacity-40"
                >
                  {tr("保存凭据", "Save token")}
                </button>
              </div>
            </div>
          ) : snapshot.ocr.engine === "custom_http" ? (
            <div className="space-y-2.5 rounded-md border border-[#dce6df] bg-[#fafbf9] p-3">
              <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-[#547063]">
                <span>
                  {tr(
                    "通用 REST OCR 接口（原生兼容 Mistral OCR `/v1/ocr`、MinerU / Doc2X 网关或自建 HTTP OCR 服务，自动提取 markdown/text/pages）",
                    "REST OCR for Mistral, MinerU, Doc2X gateways or a custom server returning Markdown, text or pages.",
                  )}
                </span>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() =>
                      void updateOcr({
                        custom_url: "https://api.mistral.ai/v1/ocr",
                        custom_model: "mistral-ocr-latest",
                        custom_auth_header: "bearer",
                      })
                    }
                    className="rounded border border-[#c6d4cb] bg-white px-2 py-0.5 text-[10px] hover:bg-[#edf3ee]"
                  >
                    {tr("填入 Mistral OCR", "Use Mistral OCR")}
                  </button>
                  <button
                    type="button"
                    onClick={() =>
                      void updateOcr({
                        custom_url: "http://127.0.0.1:8000/ocr",
                        custom_model: "",
                        custom_auth_header: "none",
                      })
                    }
                    className="rounded border border-[#c6d4cb] bg-white px-2 py-0.5 text-[10px] hover:bg-[#edf3ee]"
                  >
                    {tr("填入本地服务", "Use local server")}
                  </button>
                  <span
                    className={`rounded-full px-2 py-0.5 ${
                      snapshot.custom_ocr_saved
                        ? "bg-[#e3f2eb] text-[#1c5e4b]"
                        : "bg-[#f4eee3] text-[#8a5d17]"
                    }`}
                  >
                    {snapshot.custom_ocr_saved
                      ? tr("Key 已存入凭据库", "Key saved")
                      : tr("未存 Key", "No key")}
                  </span>
                </div>
              </div>
              <div className="grid grid-cols-1 gap-2 md:grid-cols-3">
                <label className="block md:col-span-2">
                  <span className="text-[11px] text-[#547063]">
                    Endpoint URL
                  </span>
                  <input
                    value={snapshot.ocr.custom_url}
                    onChange={(e) =>
                      patchOcrLocal({ custom_url: e.target.value })
                    }
                    onBlur={() => void saveConfigObject(buildConfig({}), false)}
                    placeholder={tr(
                      "https://api.mistral.ai/v1/ocr 或 http://127.0.0.1:8000/ocr",
                      "https://api.mistral.ai/v1/ocr or http://127.0.0.1:8000/ocr",
                    )}
                    className="mt-0.5 w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 font-mono text-[11px]"
                  />
                </label>
                <label className="block">
                  <span className="text-[11px] text-[#547063]">
                    {tr("模型名（可选）", "Model (optional)")}
                  </span>
                  <input
                    value={snapshot.ocr.custom_model}
                    onChange={(e) =>
                      patchOcrLocal({ custom_model: e.target.value })
                    }
                    onBlur={() => void saveConfigObject(buildConfig({}), false)}
                    placeholder="mistral-ocr-latest"
                    className="mt-0.5 w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 font-mono text-[11px]"
                  />
                </label>
              </div>
              <div className="flex flex-wrap items-center gap-2">
                <Select
                  value={snapshot.ocr.custom_auth_header || "bearer"}
                  onChange={(v) => void updateOcr({ custom_auth_header: v })}
                  options={[
                    { value: "bearer", label: "Authorization: Bearer" },
                    {
                      value: "x-api-key",
                      label: tr("X-API-Key 请求头", "X-API-Key header"),
                    },
                    {
                      value: "none",
                      label: tr("无需认证（本地）", "None (local)"),
                    },
                  ]}
                />
                <input
                  type="password"
                  value={customOcrKey}
                  onChange={(e) => setCustomOcrKey(e.target.value)}
                  placeholder={tr(
                    "粘贴自定义 OCR 接口 API Key（免鉴权可留空）",
                    "API key (optional without authentication)",
                  )}
                  className="flex-1 rounded border border-[#c6d4cb] bg-white px-2.5 py-1.5"
                />
                <button
                  disabled={!customOcrKey.trim()}
                  onClick={async () => {
                    try {
                      await api.saveCustomOcrKey(customOcrKey);
                      setCustomOcrKey("");
                      await load();
                      showNotice(
                        tr(
                          "自定义 OCR API Key 已存入系统凭据库。",
                          "OCR key saved.",
                        ),
                      );
                    } catch (e) {
                      showNotice(String(e), false);
                    }
                  }}
                  className="rounded bg-[#1f5d4b] px-3.5 py-1.5 font-medium text-white hover:bg-[#184b3c] disabled:opacity-40"
                >
                  {tr("保存凭据", "Save key")}
                </button>
              </div>
            </div>
          ) : (
            <div className="space-y-2.5 rounded-md border border-[#dce6df] bg-[#fafbf9] p-3">
              <p className="text-[11px] text-[#547063]">
                {tr(
                  "使用下方已配置的任意多模态 AI 服务商（如 Gemini 2.5 Flash/Pro、Claude、GPT-4o、Qwen-VL、GLM-4V、硅基流动或本地 Ollama 视觉模型）逐页渲染扫描图并转录为 Markdown。",
                  "Use a vision model from AI assistance to transcribe each scanned page into Markdown.",
                )}
              </p>
              <div className="grid grid-cols-1 gap-2 md:grid-cols-2">
                <label className="block">
                  <span className="text-[11px] text-[#547063]">
                    {tr("视觉 OCR 服务商", "Vision provider")}
                  </span>
                  <Select
                    value={snapshot.ocr.vision_provider_id ?? ""}
                    onChange={(pidVal) => {
                      const pid = pidVal || null;
                      const prov = snapshot.providers.find(
                        (p) => p.config.id === pid,
                      )?.config;
                      void updateOcr({
                        vision_provider_id: pid,
                        vision_model:
                          prov?.default_model ?? snapshot.ocr.vision_model,
                      });
                    }}
                    className="mt-0.5 w-full"
                    options={[
                      {
                        value: "",
                        label: tr(
                          "（复用下方多模态看图模型）",
                          "Use the image review model",
                        ),
                      },
                      ...snapshot.providers.map((p) => ({
                        value: p.config.id,
                        label: p.config.name,
                      })),
                    ]}
                  />
                </label>
                <label className="block">
                  <span className="text-[11px] text-[#547063]">
                    {tr("视觉 OCR 模型名", "Vision model")}
                  </span>
                  <input
                    value={snapshot.ocr.vision_model ?? ""}
                    onChange={(e) =>
                      patchOcrLocal({ vision_model: e.target.value })
                    }
                    onBlur={() => void saveConfigObject(buildConfig({}), false)}
                    placeholder={tr(
                      "如 gemini-2.5-flash / qwen-vl-max / qwen2.5vl:7b",
                      "e.g. gemini-2.5-flash / qwen-vl-max",
                    )}
                    className="mt-0.5 w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 font-mono text-[11px]"
                  />
                </label>
              </div>
              {(() => {
                const vm = (snapshot.ocr.vision_model ?? "").toLowerCase();
                const looksTextOnly =
                  vm.includes("deepseek-chat") ||
                  vm.includes("deepseek-reasoner") ||
                  vm === "qwen-plus" ||
                  vm === "qwen-max" ||
                  vm.startsWith("moonshot-v1");
                if (!looksTextOnly) return null;
                return (
                  <div className="flex items-start gap-1.5 rounded border border-[#e6d19e] bg-[#fdf7e7] px-2.5 py-1.5 text-[11px] text-[#7b5214]">
                    <AlertCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                    <span>
                      {tr("当前填写的", "Model ")}
                      <code className="font-mono">
                        {snapshot.ocr.vision_model}
                      </code>{" "}
                      {tr(
                        "属于纯文本模型，无法直接读取扫描页图像。请改为支持视觉的多模态模型（如",
                        "is text-only. Choose a vision model such as",
                      )}{" "}
                      <code className="font-mono">gemini-2.5-flash</code>、
                      <code className="font-mono">gpt-4o</code>、
                      <code className="font-mono">qwen-vl-max</code>、
                      <code className="font-mono">glm-4v-plus</code>
                      {tr(
                        "）或切换至 PaddleOCR / 自定义 HTTP OCR。",
                        "or switch to PaddleOCR or custom HTTP OCR.",
                      )}
                    </span>
                  </div>
                );
              })()}
            </div>
          )}
        </section>
      </>
    ) : (
      <>
        {" "}
        {/* 2. Multi-provider AI configurations */}
        <section className="rounded-lg border border-[#d5dfd8] bg-white p-4">
          <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
            <span className="font-semibold text-[#173c30]">
              {tr("AI 服务商", "AI providers")}
            </span>
            <div className="flex items-center gap-2">
              <Select
                value={selectedPresetId}
                onChange={setSelectedPresetId}
                options={presets.map((p) => ({ value: p.id, label: p.name }))}
              />
              <button
                onClick={addProviderFromPreset}
                className="inline-flex items-center gap-1 rounded bg-[#1f5d4b] px-3 py-1 font-medium text-white hover:bg-[#184b3c]"
              >
                <Plus className="h-3.5 w-3.5" />
                {tr("添加服务商", "Add Provider")}
              </button>
            </div>
          </div>

          {snapshot.providers.length > 0 && (
            <div className="mb-3 flex flex-wrap items-center gap-2 rounded-md border border-[#cfe0d6] bg-[#edf6f1] px-3 py-2">
              <span className="shrink-0 font-medium text-[#173c30]">
                {tr("当前默认使用的已保存 AI：", "Active Default AI:")}
              </span>
              <Select
                value={activeDefaultProviderId}
                onChange={(pid) => void setDefaultProvider(pid)}
                className="min-w-44 max-w-full flex-1"
                options={snapshot.providers.map((p) => ({
                  value: p.config.id,
                  label: tr(
                    `${p.config.name} (${p.config.default_model || "未填模型"})`,
                    `${p.config.name} (${p.config.default_model || "no model"})`,
                  ),
                }))}
              />
            </div>
          )}

          {snapshot.providers.length === 0 ? (
            <p className="py-4 text-center text-[#547063]">
              {tr(
                "尚未添加 AI 服务商。可从右上角选择主流厂商一键创建配置槽。",
                "Select a preset above to add your first provider.",
              )}
            </p>
          ) : (
            <div className="space-y-3">
              {snapshot.providers.map(({ config, key_source }, idx) => {
                const checkRes = checks[config.id];
                const kStat = keyStatus[config.id];
                const preset = presets.find((p) => p.id === config.preset_id);
                return (
                  <div
                    key={config.id}
                    className="rounded-lg border border-[#dce6df] bg-[#fafbf9] p-3"
                  >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex items-center gap-2">
                        <input
                          value={config.name}
                          onChange={(e) =>
                            patchProviderLocal(idx, { name: e.target.value })
                          }
                          onBlur={() => void flushProviders()}
                          className="w-40 rounded border border-[#c6d4cb] bg-white px-2 py-0.5 font-medium"
                        />
                        <span className="rounded bg-[#eef3ef] px-1.5 py-0.5 font-mono text-[10px] text-[#456056]">
                          {config.protocol}
                        </span>
                        <span
                          className={`rounded-full px-2 py-0.5 text-[11px] ${
                            key_source !== "none"
                              ? "bg-[#e3f2eb] text-[#1c5e4b]"
                              : config.requires_key
                                ? "bg-[#f8efe2] text-[#8a5d17]"
                                : "bg-[#eef3ef] text-[#547063]"
                          }`}
                        >
                          {key_source === "keyring"
                            ? tr("Key 已存入系统凭据库", "Key saved")
                            : key_source === "env"
                              ? tr(
                                  `读取环境变量 (${config.api_key_env})`,
                                  `From environment (${config.api_key_env})`,
                                )
                              : config.requires_key
                                ? tr("Key 未配置", "No key")
                                : tr("本地服务无需密钥", "No key needed")}
                        </span>
                      </div>
                      <div className="flex items-center gap-1.5">
                        <button
                          disabled={testingId === config.id}
                          onClick={() => runTest(config)}
                          className="inline-flex items-center gap-1 rounded border border-[#c6d4cb] bg-white px-2.5 py-1 hover:bg-[#edf3ee]"
                        >
                          <RefreshCw
                            className={`h-3 w-3 ${testingId === config.id ? "animate-spin" : ""}`}
                          />
                          {tr("测试连接 / 拉取模型", "Test & list models")}
                        </button>
                        <button
                          onClick={() => removeProvider(config.id)}
                          className="rounded border border-[#e3c7be] p-1 text-[#9e3f27] hover:bg-[#fdf2ef]"
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                        </button>
                      </div>
                    </div>

                    <div className="mt-2.5 grid grid-cols-1 gap-2 md:grid-cols-3">
                      <label className="block">
                        <span className="text-[11px] text-[#547063]">
                          Base URL
                        </span>
                        <input
                          value={config.base_url}
                          onChange={(e) =>
                            patchProviderLocal(idx, {
                              base_url: e.target.value,
                            })
                          }
                          onBlur={() => void flushProviders()}
                          className="mt-0.5 w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 font-mono text-[11px]"
                        />
                      </label>
                      <label className="block">
                        <span className="text-[11px] text-[#547063]">
                          {tr("默认模型", "Default model")}
                        </span>
                        <input
                          list={`models-${config.id}`}
                          value={config.default_model}
                          onChange={(e) =>
                            patchProviderLocal(idx, {
                              default_model: e.target.value,
                            })
                          }
                          onBlur={() => void flushProviders()}
                          className="mt-0.5 w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 font-mono text-[11px]"
                        />
                        <datalist id={`models-${config.id}`}>
                          {[
                            ...(checkRes?.models ?? []),
                            ...(preset?.suggested_models ?? []),
                          ].map((m) => (
                            <option key={m} value={m} />
                          ))}
                        </datalist>
                      </label>
                      <label className="block">
                        <span className="text-[11px] text-[#547063]">
                          {tr("可选环境变量回退", "Environment fallback")}
                        </span>
                        <input
                          value={config.api_key_env ?? ""}
                          onChange={(e) =>
                            patchProviderLocal(idx, {
                              api_key_env: e.target.value.trim() || null,
                            })
                          }
                          onBlur={() => void flushProviders()}
                          placeholder={tr(
                            "如 DEEPSEEK_API_KEY",
                            "e.g. DEEPSEEK_API_KEY",
                          )}
                          className="mt-0.5 w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 font-mono text-[11px]"
                        />
                      </label>
                    </div>

                    <div className="mt-2 flex gap-2">
                      <input
                        type="password"
                        value={keyInputs[config.id] ?? ""}
                        onChange={(e) =>
                          setKeyInputs((prev) => ({
                            ...prev,
                            [config.id]: e.target.value,
                          }))
                        }
                        onKeyDown={(e) => {
                          if (e.key === "Enter") void saveKey(config.id);
                        }}
                        placeholder={tr(
                          "粘贴该平台 API Key，回车或点右侧按钮存入系统凭据库",
                          "Paste the API key and press Enter to save it securely",
                        )}
                        className="flex-1 rounded border border-[#c6d4cb] bg-white px-2 py-1"
                      />
                      <button
                        type="button"
                        disabled={
                          savingKeyId === config.id ||
                          !keyInputs[config.id]?.trim()
                        }
                        onClick={() => void saveKey(config.id)}
                        className="inline-flex items-center gap-1 rounded bg-[#1f5d4b] px-3 py-1 font-medium text-white hover:bg-[#184b3c] disabled:opacity-40"
                      >
                        <KeyRound className="h-3 w-3" />
                        {savingKeyId === config.id
                          ? tr("保存中…", "Saving…")
                          : tr("存入凭据库", "Save key")}
                      </button>
                    </div>

                    {kStat && (
                      <div
                        className={`mt-1.5 flex items-center gap-1.5 text-[11px] ${
                          kStat.ok ? "text-[#1b5e49]" : "text-[#9e3f27]"
                        }`}
                      >
                        {kStat.ok ? (
                          <CheckCircle2 className="h-3.5 w-3.5" />
                        ) : (
                          <AlertCircle className="h-3.5 w-3.5" />
                        )}
                        {kStat.text}
                      </div>
                    )}

                    {checkRes && (
                      <div
                        className={`mt-1.5 flex items-center gap-1.5 text-[11px] ${
                          checkRes.ok ? "text-[#1b5e49]" : "text-[#9e3f27]"
                        }`}
                      >
                        {checkRes.ok ? (
                          <CheckCircle2 className="h-3.5 w-3.5" />
                        ) : (
                          <AlertCircle className="h-3.5 w-3.5" />
                        )}
                        {checkRes.message}（{checkRes.latency_ms} ms）
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </section>
        {/* 3. Optional Per-Task Model Routing (collapsible; default auto-uses first provider) */}
        <section className="rounded-lg border border-[#d5dfd8] bg-white p-4">
          <button
            type="button"
            onClick={() => setShowAdvancedRouting((s) => !s)}
            className="flex w-full items-center justify-between text-left"
          >
            <div>
              <div className="font-semibold text-[#173c30]">
                {tr("分别设置各项任务的模型", "Choose a model for each task")}
              </div>
              <p className="mt-0.5 text-[11px] text-[#547063]">
                {tr(
                  "默认自动使用上方已配置的首个 AI 服务商；仅在需要单独指定多模态看图模型（AI 请求查看原图时调用）时设置。",
                  "Use the default provider or select a different model for a specific task.",
                )}
              </p>
            </div>
            {showAdvancedRouting ? (
              <ChevronDown className="h-4 w-4 shrink-0 text-[#547063]" />
            ) : (
              <ChevronRight className="h-4 w-4 shrink-0 text-[#547063]" />
            )}
          </button>

          {showAdvancedRouting && (
            <div className="mt-3 grid grid-cols-1 gap-3 border-t border-[#e5ede8] pt-3 md:grid-cols-3">
              {(
                [
                  [
                    "proofread",
                    tr("文本校勘与排版修复", "Proofreading and layout"),
                    tr("自动使用默认服务商", "Default provider"),
                  ],
                  [
                    "structure",
                    tr("EPUB 结构分析", "EPUB structure"),
                    tr("自动使用默认服务商", "Default provider"),
                  ],
                  [
                    "vision",
                    tr("多模态看图复核（可选）", "Image review (optional)"),
                    tr(
                      "未绑定（AI 请求看图时标入疑页）",
                      "Unassigned (flag pages for review)",
                    ),
                  ],
                ] as const
              ).map(([role, label, emptyLabel]) => {
                const current = snapshot.roles[role];
                return (
                  <div
                    key={role}
                    className="space-y-1.5 rounded border border-[#dce6df] bg-[#fafbf9] p-2.5"
                  >
                    <div className="font-medium text-[#173c30]">{label}</div>
                    <Select
                      value={current?.provider_id ?? ""}
                      onChange={(v) => void updateRole(role, v)}
                      className="w-full"
                      options={[
                        { value: "", label: emptyLabel },
                        ...snapshot.providers.map((p) => ({
                          value: p.config.id,
                          label: p.config.name,
                        })),
                      ]}
                    />
                    {current && (
                      <input
                        value={current.model}
                        onChange={(e) =>
                          updateRole(role, current.provider_id, e.target.value)
                        }
                        placeholder={tr("模型名", "Model")}
                        className="w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 font-mono text-[11px]"
                      />
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </section>
      </>
    );
  };
  const about = (
    <>
      {" "}
      {/* 4. Remote Auto-Update */}
      <section className="rounded-lg border border-[#d5dfd8] bg-white p-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <div className="font-semibold text-[#173c30]">TelystaScribe</div>
            <p className="mt-0.5 text-[11px] text-[#547063]">
              {tr("当前版本 v", "Version v")}
              {appVersion} · {updateStatus}
            </p>
          </div>
          <button
            disabled={checkingUpdate}
            onClick={checkForAppUpdate}
            className="inline-flex items-center gap-1.5 rounded bg-[#1f5d4b] px-3.5 py-1.5 font-medium text-white hover:bg-[#184b3c] disabled:opacity-40"
          >
            <DownloadCloud className="h-4 w-4" />
            {checkingUpdate
              ? tr("检查中…", "Checking…")
              : tr("检查远端更新", "Check for updates")}
          </button>
        </div>
      </section>
    </>
  );
  return (
    <div
      className="settings-veil"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={tr("设置", "Settings")}
        className="settings-window"
      >
        <nav aria-label={tr("设置分类", "Settings sections")}>
          <strong>{tr("设置", "Settings")}</strong>
          {categories.map(([id, name, , Icon]) => (
            <button
              key={id}
              aria-current={category === id ? "page" : undefined}
              onClick={() => switchTo(id)}
            >
              <Icon size={17} />
              {name}
            </button>
          ))}
          <small>TelystaScribe　v{appVersion}</small>
        </nav>
        <section className="flex min-w-0 flex-col overflow-hidden">
          <header>
            <div>
              <h2>{current[1]}</h2>
              <p>{current[2]}</p>
            </div>
            <button
              onClick={onClose}
              aria-label={tr("关闭设置", "Close settings")}
            >
              <X size={19} />
            </button>
          </header>
          <div
            className="settings-body"
            ref={(el) => {
              if (el && el.dataset.tab !== category) {
                el.dataset.tab = category;
                el.scrollTop = 0;
              }
            }}
          >
            <EngineSettings
              category={category}
              project={project}
              openBook={openBook}
              notify={onNotify}
            />
            {category === "about" && about}
            {(category === "remote" || category === "ai") &&
              (snapshot ? (
                servicePanel(snapshot)
              ) : loadError ? (
                <button onClick={() => void load()}>
                  {tr("加载失败，点击重试", "Could not load. Retry")}
                </button>
              ) : (
                <p>{tr("正在读取服务配置…", "Loading services…")}</p>
              ))}
          </div>
        </section>
      </div>
    </div>
  );
}
