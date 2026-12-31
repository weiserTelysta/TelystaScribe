import { useLocale } from "../lib/i18n";
import { useRef, useState } from "react";
import type {
  ChapterSummary,
  BookStudioState,
  StructureConfig,
} from "../lib/types";

export function RepeatedTitles({
  studio,
  current,
  apply,
  inspect,
  disabled,
}: {
  studio: BookStudioState;
  current: number;
  apply: (next: StructureConfig, target: number) => Promise<boolean>;
  inspect: (index: number) => void;
  disabled: boolean;
}) {
  const { tr } = useLocale();
  const dialog = useRef<HTMLDialogElement>(null);
  const [selection, select] = useState<string[]>([]);
  const [busy, working] = useState(false);
  let offset = 0;
  const duplicates: {
    chapter: ChapterSummary;
    key: string;
    previous: number;
  }[] = [];
  const normalize = (s: string) => s.replace(/\s+/g, "");
  studio.toc.forEach((chapter, i) => {
    const b = studio.blocks[offset];
    offset += chapter.block_count;
    const prev = studio.toc[i - 1];
    if (
      !prev ||
      !b ||
      !prev.end_page ||
      prev.end_page + 1 !== chapter.start_page ||
      b.block_index !== 0 ||
      !b.kind.startsWith("heading")
    )
      return;
    const rule = studio.structure.block_overrides[b.key];
    if (
      rule?.split_chapter_before ||
      rule?.custom_title ||
      rule?.toc_level ||
      rule?.toc_rank != null ||
      (rule?.role && rule.role !== "auto")
    )
      return;
    if (
      normalize(prev.title) === normalize(chapter.title) &&
      normalize(b.text.replace(/^#+\s*/, "")) === normalize(chapter.title)
    ) {
      duplicates.push({
        chapter,
        key: b.key,
        previous: prev.start_page ?? prev.end_page,
      });
    }
  });
  if (!duplicates.length) return null;
  const chosen = duplicates.filter((x) => selection.includes(x.key));
  const merge = async () => {
    const rules = { ...studio.structure.block_overrides };
    for (const { key } of chosen)
      rules[key] = {
        ...rules[key],
        role: "ignore",
        split_chapter_before: false,
        merge_with_previous_chapter: true,
      };
    working(true);
    try {
      if (
        await apply(
          { ...studio.structure, block_overrides: rules },
          current - chosen.filter((x) => x.chapter.index <= current).length,
        )
      ) {
        select([]);
        dialog.current?.close();
      }
    } finally {
      working(false);
    }
  };
  return (
    <>
      <button
        className="repeat-hint"
        disabled={disabled}
        onClick={() => dialog.current?.showModal()}
      >
        {tr("复核相邻同名章节", "Review repeated titles ")}
        <strong>{duplicates.length}</strong>
      </button>
      <dialog
        ref={dialog}
        aria-label={tr("复核相邻同名章节", "Review repeated titles")}
        className="repeat-review"
        onCancel={(e) => {
          if (busy) e.preventDefault();
        }}
      >
        <h2>{tr("复核相邻同名章节", "Review repeated titles")}</h2>
        <p>
          {tr(
            "这些页首标题可能是重复页眉。勾选后，该标题会从排版中隐藏，正文并入前章。原始识别稿保留，可撤销。",
            "These titles may be running headers. Hide selected titles and merge their text into the previous chapter. You can undo this without changing the OCR source.",
          )}
        </p>
        <label>
          <input
            type="checkbox"
            checked={chosen.length === duplicates.length}
            onChange={(e) =>
              select(e.target.checked ? duplicates.map((x) => x.key) : [])
            }
          />{" "}
          {tr("全选", "Select all")}
        </label>
        <div>
          {duplicates.map(({ key, chapter, previous }) => (
            <div key={key}>
              <label>
                <input
                  type="checkbox"
                  checked={selection.includes(key)}
                  onChange={(e) =>
                    select(
                      e.target.checked
                        ? [...selection, key]
                        : selection.filter((x) => x !== key),
                    )
                  }
                />
                <span>
                  {chapter.title}
                  <small>
                    {tr("第", "From page ")}
                    {previous} {tr("页起 · 第", " · repeated on page ")}
                    {chapter.start_page} {tr("页再次出现", " ")}
                  </small>
                </span>
              </label>
              <button
                disabled={busy}
                onClick={() => {
                  dialog.current?.close();
                  inspect(chapter.index);
                }}
              >
                {tr("查看第", "View page ")}
                {chapter.start_page} {tr("页", " ")}
              </button>
            </div>
          ))}
        </div>
        <footer>
          <button
            disabled={busy}
            onClick={() => {
              select([]);
              dialog.current?.close();
            }}
          >
            {tr("取消", "Cancel")}
          </button>
          <button
            disabled={busy || !chosen.length}
            onClick={() => void merge()}
          >
            {tr("合并所选", "Merge selected (")}
            {chosen.length} {tr("项", ")")}
          </button>
        </footer>
      </dialog>
    </>
  );
}
