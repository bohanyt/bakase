import type { ComponentProps, ReactNode } from "react";
import { defaultComponents, type ExtraProps } from "streamdown";
import { cellTextLength, SHORT_CELL } from "./answerCellText";

function shortClass(children: ReactNode, className?: string) {
  return cellTextLength(children) <= SHORT_CELL ? [className, "cell-short"].filter(Boolean).join(" ") : className;
}

export function AnswerTd(props: ComponentProps<"td"> & ExtraProps) {
  return <defaultComponents.td {...props} className={shortClass(props.children, props.className)} />;
}

export function AnswerTh(props: ComponentProps<"th"> & ExtraProps) {
  return <defaultComponents.th {...props} className={shortClass(props.children, props.className)} />;
}
