import type { BookProfile, Direction, Typography } from "./types";

export interface ProfilePresetInfo {
  value: BookProfile;
  shortLabel: string;
  label: string;
  description: string;
  writing_mode: Direction;
  typography: Typography;
}

export const BOOK_PROFILE_PRESETS: ProfilePresetInfo[] = [
  {
    value: "historical",
    shortLabel: "历史文献",
    label: "历史文献 / 译著专著（多级标题 · 严格注记 · 年表）",
    description: "宋体 1.82 行距、2em 首行缩进、横排，适配中译史书与文献专著",
    writing_mode: "Horizontal",
    typography: {
      font_preset: "songti",
      line_height: 1.82,
      indent_em: 2.0,
      vertical_tcy: true,
    },
  },
  {
    value: "academic_monograph",
    shortLabel: "学术考据",
    label: "学术论文 / 注释考据（章节底线 · 楷体引文 · 紧凑注文）",
    description: "强化 H1–H3 层级与高密度脚注区分，适合学术专著与注疏本",
    writing_mode: "Horizontal",
    typography: {
      font_preset: "songti",
      line_height: 1.75,
      indent_em: 2.0,
      vertical_tcy: true,
    },
  },
  {
    value: "classical_poetry",
    shortLabel: "古籍诗集",
    label: "古籍诗集 / 词曲选本（五七言分行 · 圈号集注 · 楷体）",
    description: "自动识别五七言律绝分行与圈号集注，默认楷体舒朗行距",
    writing_mode: "Horizontal",
    typography: {
      font_preset: "kaiti",
      line_height: 1.9,
      indent_em: 2.0,
      vertical_tcy: true,
    },
  },
  {
    value: "classical_vertical",
    shortLabel: "传统竖排",
    label: "传统竖排古籍（右翻 RTL · 仿宋 · 纵中横）",
    description: "默认竖排右翻、纵中横数字与 1.95 舒朗行距，适合繁中古籍线装风",
    writing_mode: "Vertical",
    typography: {
      font_preset: "fangsong",
      line_height: 1.95,
      indent_em: 2.0,
      vertical_tcy: true,
    },
  },
  {
    value: "literary_fiction",
    shortLabel: "文学小说",
    label: "文学小说 / 散文随笔（居中章题 · 流畅段落）",
    description: "关闭古籍圈注启发式，章题居中留白，适合小说、传记与散文",
    writing_mode: "Horizontal",
    typography: {
      font_preset: "songti",
      line_height: 1.8,
      indent_em: 2.0,
      vertical_tcy: true,
    },
  },
  {
    value: "bilingual_edition",
    shortLabel: "双语典籍",
    label: "双语对照 / 宗教典籍（无首行缩进 · 外文友好断行）",
    description: "适合中英/拉丁对照、铭文与咒语典籍，宽松段距与长词断行",
    writing_mode: "Horizontal",
    typography: {
      font_preset: "songti",
      line_height: 1.82,
      indent_em: 0.0,
      vertical_tcy: true,
    },
  },
  {
    value: "modern_prose",
    shortLabel: "现代通识",
    label: "现代通识 / 技术文档（纯 Markdown · 黑体无缩进）",
    description: "纯 Markdown 严格结构，黑体清晰层级，段间留白分明",
    writing_mode: "Horizontal",
    typography: {
      font_preset: "heiti",
      line_height: 1.72,
      indent_em: 0.0,
      vertical_tcy: true,
    },
  },
];

export const PROFILE_SHORT_LABELS: Record<BookProfile, string> = Object.fromEntries(
  BOOK_PROFILE_PRESETS.map((p) => [p.value, p.shortLabel])
) as Record<BookProfile, string>;
