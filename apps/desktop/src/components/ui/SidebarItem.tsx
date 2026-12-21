import type { ButtonHTMLAttributes } from "react";
import { cn } from "../../lib/utils";

type SidebarItemProps = ButtonHTMLAttributes<HTMLButtonElement> & {
  /** Marks the item for the current route: tinted fill, accent bar and `aria-current="page"`. */
  active?: boolean;
};

// State colors come from the theme tokens in src/index.css; their contrast is
// asserted in src/features/sidebar/sidebar-contrast.test.ts.
export function SidebarItem({ active, className, ...props }: SidebarItemProps) {
  return (
    <button
      type="button"
      aria-current={active ? "page" : undefined}
      className={cn(
        "relative flex w-full min-w-0 items-center gap-2 overflow-hidden rounded-md px-2.5 py-2 text-left text-[13px] font-medium text-[var(--app-ink)] transition-colors",
        "hover:bg-[var(--app-surface-hover)]",
        "focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-[var(--app-accent)]",
        "disabled:pointer-events-none disabled:opacity-50",
        active &&
          "bg-[var(--app-surface-active)] font-semibold hover:bg-[var(--app-surface-active)] before:absolute before:inset-y-1.5 before:left-0 before:w-[3px] before:rounded-full before:bg-[var(--app-accent-strong)]",
        className
      )}
      {...props}
    />
  );
}
