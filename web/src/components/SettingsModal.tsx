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

interface Props {
  openModal: boolean;
  onClose: () => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

export function SettingsModal({ openModal, onClose, onNotify }: Props) {
  const { tr } = useLocale();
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

  const [updateStatus, setUpdateStatus] = useState<string>("尚未检查更新");
  const [checkingUpdate, setCheckingUpdate] = useState(false);

  const showNotice = (text: string, ok = true) => {
    onNotify(text, !ok);
  };

  const load = async () => {
    try {
      const [p, s] = await Promise.all([api.getAiPresets(), api.getAiConfig()]);
      setPresets(p);
      setSnapshot(s);
    } catch (e) {
      showNotice(String(e), false);
    }
  };

  useEffect(() => {
    if (openModal) {
      void load();
    }
  }, [openModal]);

  // Close settings modal on Escape
  useEffect(() => {
    if (!openModal) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [openModal, onClose]);

  if (!openModal || !snapshot) return null;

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
      prev ? { ...prev, ocr: { ...prev.ocr, ...patch } } : prev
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
    const nextProviders = [...snapshot.providers.map((x) => x.config), nextProvider];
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
    await saveConfigObject(buildConfig({ providers: nextProviders, roles: nextRoles }));
    showNotice(`已添加 ${preset.name} 配置槽。`);
  };

  const patchProviderLocal = (idx: number, patch: Partial<ProviderConfig>) => {
    setSnapshot((prev) => {
      if (!prev) return prev;
      return {
        ...prev,
        providers: prev.providers.map((x, i) =>
          i === idx ? { ...x, config: { ...x.config, ...patch } } : x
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
      })
    );
    showNotice("已删除该服务商配置及其密钥。");
  };

  const saveKey = async (providerId: string) => {
    const raw = keyInputs[providerId]?.trim();
    if (!raw) {
      setKeyStatus((prev) => ({
        ...prev,
        [providerId]: { ok: false, text: "请先粘贴 API Key。" },
      }));
      return;
    }
    setSavingKeyId(providerId);
    try {
      await api.saveProviderKey(providerId, raw);
      setKeyInputs((prev) => ({ ...prev, [providerId]: "" }));
      setKeyStatus((prev) => ({
        ...prev,
        [providerId]: { ok: true, text: "API Key 已加密存入系统凭据库。" },
      }));
      // Auto-bind proofread & structure roles if still unset so user can immediately start proofreading
      const prov = snapshot.providers.find((p) => p.config.id === providerId)?.config;
      if (prov && prov.default_model && (!snapshot.roles.proofread || !snapshot.roles.structure)) {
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
      showNotice("API Key 已加密存入系统凭据库，可直接开始 AI 校勘。");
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
    model?: string
  ) => {
    if (!providerId) {
      await saveConfigObject(
        buildConfig({ roles: { ...snapshot.roles, [role]: null } })
      );
      return;
    }
    const prov = snapshot.providers.find((p) => p.config.id === providerId)?.config;
    const chosenModel = model ?? prov?.default_model ?? "";
    await saveConfigObject(
      buildConfig({
        roles: {
          ...snapshot.roles,
          [role]: { provider_id: providerId, model: chosenModel },
        },
      })
    );
  };

  const checkForAppUpdate = async () => {
    setCheckingUpdate(true);
    setUpdateStatus("正在检查 GitHub Releases 最新版本…");
    try {
      const update = await check();
      if (!update) {
        setUpdateStatus("当前已是最新版本。");
        return;
      }
      setUpdateStatus(`发现新版本 ${update.version}，正在下载并校验签名…`);
      await update.downloadAndInstall();
      setUpdateStatus("更新已安装，正在重启应用…");
      await relaunch();
    } catch (e) {
      setUpdateStatus(`检查更新失败：${e}`);
    } finally {
      setCheckingUpdate(false);
    }
  };

  const setDefaultProvider = async (providerId: string) => {
    const prov = snapshot.providers.find((p) => p.config.id === providerId)?.config;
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
      })
    );
    showNotice(`已切换默认 AI 为 ${prov.name}（${prov.default_model || "未填模型"}）。`);
  };

  const activeDefaultProviderId =
    snapshot.roles.proofread?.provider_id ??
    snapshot.providers[0]?.config.id ??
    "";

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/35 p-4"
      onClick={onClose}
    >
      <div
        className="flex max-h-[90vh] w-full max-w-4xl flex-col overflow-hidden rounded-xl bg-[#f4f6f2] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#d5dfd8] bg-[#fafbf8] px-5 py-3.5">
          <div>
            <h2 className="text-base font-semibold text-[#173c30]">
              {tr(
                "设置 · OCR 引擎选择、多平台 AI 服务与远端更新",
                "Settings · OCR Engines, Multi-Provider AI & Auto-Update"
              )}
            </h2>
            <p className="text-xs text-[#547063]">
              {tr(
                "所有密钥合并存入系统凭据库单一保险库条目（单次会话最多解锁一次；亦支持环境变量如 TELYSTA_PADDLE_TOKEN / DEEPSEEK_API_KEY 免钥匙串弹窗）",
                "All secrets are stored in a single OS Keychain vault item (at most one unlock per session; optional env vars like TELYSTA_PADDLE_TOKEN / DEEPSEEK_API_KEY bypass Keychain prompts)."
              )}
            </p>
          </div>
          <button
            onClick={onClose}
            className="rounded p-1.5 text-[#547063] hover:bg-[#e8efe9]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="flex-1 space-y-5 overflow-y-auto p-5 text-xs">
          {/* 1. Vendor-Neutral Selectable OCR Engine */}
          <section className="rounded-lg border border-[#d5dfd8] bg-white p-4">
            <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
              <span className="font-semibold text-[#173c30]">
                {tr(
                  "1. OCR 识别接口（不绑定单一厂商，支持自定义 HTTP / 多模态 AI / PaddleOCR 协议）",
                  "1. OCR Interface (Vendor-Neutral: AI Vision / Custom HTTP / PaddleOCR Protocol)"
                )}
              </span>
              <div className="inline-flex flex-wrap rounded border border-[#c6d4cb] bg-[#f4f7f5] p-0.5">
                {(
                  [
                    ["ai_vision", tr("AI 视觉模型 OCR", "AI Vision OCR")],
                    ["custom_http", tr("自定义 HTTP OCR", "Custom HTTP OCR")],
                    ["paddle_ocr", tr("PaddleOCR 版面协议", "PaddleOCR Protocol")],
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
                    异步版面解析协议（兼容百度 AI Studio、自建 PaddleOCR Server 或第三方兼容接口，本地接口可不填 Token）
                  </span>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() =>
                        void updateOcr({
                          paddle_url: "https://paddleocr.aistudio-app.com/api/v2/ocr/jobs",
                          paddle_model: "PaddleOCR-VL-1.8",
                        })
                      }
                      className="rounded border border-[#c6d4cb] bg-white px-2 py-0.5 text-[10px] hover:bg-[#edf3ee]"
                    >
                      填入 AI Studio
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
                      填入本地自建
                    </button>
                    <span
                      className={`rounded-full px-2 py-0.5 ${
                        snapshot.paddle_saved
                          ? "bg-[#e3f2eb] text-[#1c5e4b]"
                          : "bg-[#f4eee3] text-[#8a5d17]"
                      }`}
                    >
                      {snapshot.paddle_saved ? "Token 已存入凭据库" : "未存 Token"}
                    </span>
                  </div>
                </div>
                <div className="grid grid-cols-1 gap-2 md:grid-cols-3">
                  <label className="block md:col-span-2">
                    <span className="text-[11px] text-[#547063]">API Endpoint URL</span>
                    <input
                      value={snapshot.ocr.paddle_url}
                      onChange={(e) => patchOcrLocal({ paddle_url: e.target.value })}
                      onBlur={() => void saveConfigObject(buildConfig({}), false)}
                      placeholder="https://... 或 http://127.0.0.1:8080/api/v2/ocr/jobs"
                      className="mt-0.5 w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 font-mono text-[11px]"
                    />
                  </label>
                  <label className="block">
                    <span className="text-[11px] text-[#547063]">模型名</span>
                    <input
                      value={snapshot.ocr.paddle_model}
                      onChange={(e) => patchOcrLocal({ paddle_model: e.target.value })}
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
                          showNotice("OCR Access Token 已存入系统凭据库。");
                        } catch (err) {
                          showNotice(String(err), false);
                        }
                      }
                    }}
                    placeholder="粘贴 Access Token（本地免鉴权服务可留空）"
                    className="flex-1 rounded border border-[#c6d4cb] bg-white px-2.5 py-1.5"
                  />
                  <button
                    disabled={!paddleToken.trim()}
                    onClick={async () => {
                      try {
                        await api.savePaddleKey(paddleToken);
                        setPaddleToken("");
                        await load();
                        showNotice("OCR Access Token 已存入系统凭据库。");
                      } catch (e) {
                        showNotice(String(e), false);
                      }
                    }}
                    className="rounded bg-[#1f5d4b] px-3.5 py-1.5 font-medium text-white hover:bg-[#184b3c] disabled:opacity-40"
                  >
                    保存凭据
                  </button>
                </div>
              </div>
            ) : snapshot.ocr.engine === "custom_http" ? (
              <div className="space-y-2.5 rounded-md border border-[#dce6df] bg-[#fafbf9] p-3">
                <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-[#547063]">
                  <span>
                    通用 REST OCR 接口（原生兼容 Mistral OCR `/v1/ocr`、MinerU / Doc2X 网关或自建 HTTP OCR 服务，自动提取 markdown/text/pages）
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
                      填入 Mistral OCR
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
                      填入本地服务
                    </button>
                    <span
                      className={`rounded-full px-2 py-0.5 ${
                        snapshot.custom_ocr_saved
                          ? "bg-[#e3f2eb] text-[#1c5e4b]"
                          : "bg-[#f4eee3] text-[#8a5d17]"
                      }`}
                    >
                      {snapshot.custom_ocr_saved ? "Key 已存入凭据库" : "未存 Key"}
                    </span>
                  </div>
                </div>
                <div className="grid grid-cols-1 gap-2 md:grid-cols-3">
                  <label className="block md:col-span-2">
                    <span className="text-[11px] text-[#547063]">Endpoint URL</span>
                    <input
                      value={snapshot.ocr.custom_url}
                      onChange={(e) => patchOcrLocal({ custom_url: e.target.value })}
                      onBlur={() => void saveConfigObject(buildConfig({}), false)}
                      placeholder="https://api.mistral.ai/v1/ocr 或 http://127.0.0.1:8000/ocr"
                      className="mt-0.5 w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 font-mono text-[11px]"
                    />
                  </label>
                  <label className="block">
                    <span className="text-[11px] text-[#547063]">模型名（可选）</span>
                    <input
                      value={snapshot.ocr.custom_model}
                      onChange={(e) => patchOcrLocal({ custom_model: e.target.value })}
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
                      { value: "x-api-key", label: "X-API-Key 请求头" },
                      { value: "none", label: "无需认证（本地）" },
                    ]}
                  />
                  <input
                    type="password"
                    value={customOcrKey}
                    onChange={(e) => setCustomOcrKey(e.target.value)}
                    placeholder="粘贴自定义 OCR 接口 API Key（免鉴权可留空）"
                    className="flex-1 rounded border border-[#c6d4cb] bg-white px-2.5 py-1.5"
                  />
                  <button
                    disabled={!customOcrKey.trim()}
                    onClick={async () => {
                      try {
                        await api.saveCustomOcrKey(customOcrKey);
                        setCustomOcrKey("");
                        await load();
                        showNotice("自定义 OCR API Key 已存入系统凭据库。");
                      } catch (e) {
                        showNotice(String(e), false);
                      }
                    }}
                    className="rounded bg-[#1f5d4b] px-3.5 py-1.5 font-medium text-white hover:bg-[#184b3c] disabled:opacity-40"
                  >
                    保存凭据
                  </button>
                </div>
              </div>
            ) : (
              <div className="space-y-2.5 rounded-md border border-[#dce6df] bg-[#fafbf9] p-3">
                <p className="text-[11px] text-[#547063]">
                  使用下方已配置的任意多模态 AI 服务商（如 Gemini 2.5 Flash/Pro、Claude、GPT-4o、Qwen-VL、GLM-4V、硅基流动或本地 Ollama 视觉模型）逐页渲染扫描图并转录为 Markdown。
                </p>
                <div className="grid grid-cols-1 gap-2 md:grid-cols-2">
                  <label className="block">
                    <span className="text-[11px] text-[#547063]">视觉 OCR 服务商</span>
                    <Select
                      value={snapshot.ocr.vision_provider_id ?? ""}
                      onChange={(pidVal) => {
                        const pid = pidVal || null;
                        const prov = snapshot.providers.find(
                          (p) => p.config.id === pid
                        )?.config;
                        void updateOcr({
                          vision_provider_id: pid,
                          vision_model: prov?.default_model ?? snapshot.ocr.vision_model,
                        });
                      }}
                      className="mt-0.5 w-full"
                      options={[
                        { value: "", label: "（复用下方多模态看图模型）" },
                        ...snapshot.providers.map((p) => ({
                          value: p.config.id,
                          label: p.config.name,
                        })),
                      ]}
                    />
                  </label>
                  <label className="block">
                    <span className="text-[11px] text-[#547063]">视觉 OCR 模型名</span>
                    <input
                      value={snapshot.ocr.vision_model ?? ""}
                      onChange={(e) =>
                        patchOcrLocal({ vision_model: e.target.value })
                      }
                      onBlur={() => void saveConfigObject(buildConfig({}), false)}
                      placeholder="如 gemini-2.5-flash / qwen-vl-max / qwen2.5vl:7b"
                      className="mt-0.5 w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 font-mono text-[11px]"
                    />
                  </label>
                </div>
              </div>
            )}
          </section>

          {/* 2. Multi-provider AI configurations */}
          <section className="rounded-lg border border-[#d5dfd8] bg-white p-4">
            <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
              <span className="font-semibold text-[#173c30]">
                {tr(
                  "2. 多平台 AI 服务商（内置主流厂商预设 + 本地 Ollama / LM Studio）",
                  "2. Multi-Provider AI Services (Cloud Presets + Local Ollama / LM Studio)"
                )}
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
                    label: `${p.config.name} (${p.config.default_model || "未填模型"})`,
                  }))}
                />
              </div>
            )}

            {snapshot.providers.length === 0 ? (
              <p className="py-4 text-center text-[#547063]">
                尚未添加 AI 服务商。可从右上角选择主流厂商一键创建配置槽。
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
                              ? "Key 已存入系统凭据库"
                              : key_source === "env"
                                ? `读取环境变量 (${config.api_key_env})`
                                : config.requires_key
                                  ? "Key 未配置"
                                  : "本地服务无需密钥"}
                          </span>
                        </div>
                        <div className="flex items-center gap-1.5">
                          <button
                            disabled={testingId === config.id}
                            onClick={() => runTest(config)}
                            className="inline-flex items-center gap-1 rounded border border-[#c6d4cb] bg-white px-2.5 py-1 hover:bg-[#edf3ee]"
                          >
                            <RefreshCw
                              className={`h-3 w-3 ${
                                testingId === config.id ? "animate-spin" : ""
                              }`}
                            />
                            测试连接 / 拉取模型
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
                          <span className="text-[11px] text-[#547063]">Base URL</span>
                          <input
                            value={config.base_url}
                            onChange={(e) =>
                              patchProviderLocal(idx, { base_url: e.target.value })
                            }
                            onBlur={() => void flushProviders()}
                            className="mt-0.5 w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 font-mono text-[11px]"
                          />
                        </label>
                        <label className="block">
                          <span className="text-[11px] text-[#547063]">默认模型</span>
                          <input
                            list={`models-${config.id}`}
                            value={config.default_model}
                            onChange={(e) =>
                              patchProviderLocal(idx, { default_model: e.target.value })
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
                            可选环境变量回退
                          </span>
                          <input
                            value={config.api_key_env ?? ""}
                            onChange={(e) =>
                              patchProviderLocal(idx, {
                                api_key_env: e.target.value.trim() || null,
                              })
                            }
                            onBlur={() => void flushProviders()}
                            placeholder="如 DEEPSEEK_API_KEY"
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
                          placeholder="粘贴该平台 API Key，回车或点右侧按钮存入系统凭据库"
                          className="flex-1 rounded border border-[#c6d4cb] bg-white px-2 py-1"
                        />
                        <button
                          type="button"
                          disabled={
                            savingKeyId === config.id || !keyInputs[config.id]?.trim()
                          }
                          onClick={() => void saveKey(config.id)}
                          className="inline-flex items-center gap-1 rounded bg-[#1f5d4b] px-3 py-1 font-medium text-white hover:bg-[#184b3c] disabled:opacity-40"
                        >
                          <KeyRound className="h-3 w-3" />
                          {savingKeyId === config.id ? "保存中…" : "存入凭据库"}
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
                  3. 高级：按任务拆分模型与多模态看图模型（可选）
                </div>
                <p className="mt-0.5 text-[11px] text-[#547063]">
                  默认自动使用上方已配置的首个 AI 服务商；仅在需要单独指定多模态看图模型（AI 请求查看原图时调用）时设置。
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
                    ["proofread", "文本校勘与排版修复", "自动使用默认服务商"],
                    ["structure", "EPUB 结构分析", "自动使用默认服务商"],
                    ["vision", "多模态看图复核（可选）", "未绑定（AI 请求看图时标入疑页）"],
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
                          placeholder="模型名"
                          className="w-full rounded border border-[#c6d4cb] bg-white px-2 py-1 font-mono text-[11px]"
                        />
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </section>

          {/* 4. Remote Auto-Update */}
          <section className="rounded-lg border border-[#d5dfd8] bg-white p-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div>
                <div className="font-semibold text-[#173c30]">
                  4. 应用版本与远端自动更新（GitHub Releases + Minisign 验签）
                </div>
                <p className="mt-0.5 text-[11px] text-[#547063]">
                  当前版本 v0.3.0 · {updateStatus}
                </p>
              </div>
              <button
                disabled={checkingUpdate}
                onClick={checkForAppUpdate}
                className="inline-flex items-center gap-1.5 rounded bg-[#1f5d4b] px-3.5 py-1.5 font-medium text-white hover:bg-[#184b3c] disabled:opacity-40"
              >
                <DownloadCloud className="h-4 w-4" />
                {checkingUpdate ? "检查中…" : "检查远端更新"}
              </button>
            </div>
          </section>
        </div>
      </div>
    </div>
  );
}
