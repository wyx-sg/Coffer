// src/components/ui/button.tsx
// The one button (Foundations · Buttons): five kinds, three sizes, square icon-only boxes.
import * as React from "react";
import { Slot } from "@radix-ui/react-slot";
import { cva, type VariantProps } from "class-variance-authority";
import { Spinner } from "@/components/ui/spinner";
import { cn } from "@/lib/utils";

// Kinds (Foundations name → variant):
//   primary      → `default`       accent fill, no border. One per view.
//   secondary    → `outline`, `secondary` (the same look; both names are in use)
//   ghost        → `ghost`         dismissive actions
//   danger       → `danger`        outline danger, where data is lost
//   danger-solid → `destructive`, `danger-solid`   the confirm button of a delete
//   `link` is inline accent text, underlined on hover.
// Sizes: `sm` 26, `default` (md) 30, `lg` 36. Icon-only boxes are square =
// height: `icon` and `icon-md` are 30 (md), `icon-sm` is 26 (sm).
// Every kind has a 1px border (transparent where the board says "no border")
// so switching kind never shifts layout by a pixel.
// `loading`: the spinner replaces the leading icon, the width is kept (the
// label stays), the button is disabled and reads busy at opacity .8 rather
// than the disabled .45 — it is working, not unavailable.
const buttonVariants = cva(
  [
    "inline-flex items-center justify-center gap-1.5 whitespace-nowrap rounded-lg border font-label",
    "transition-[background-color,border-color,color,box-shadow,filter,transform] duration-150 ease-out",
    "active:scale-[.97]",
    "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-focus-ring focus-visible:ring-offset-2 focus-visible:ring-offset-surface",
    "disabled:pointer-events-none disabled:opacity-disabled",
    "[&_svg]:pointer-events-none [&_svg]:size-3.5 [&_svg]:shrink-0 [&_svg]:stroke-[1.75]",
  ],
  {
    variants: {
      variant: {
        default:
          "border-transparent bg-accent text-accent-foreground shadow-control hover:bg-accent-hover active:bg-accent-active",
        outline:
          "border-border bg-surface-raised text-text shadow-control hover:border-border-strong hover:bg-surface-hover active:bg-surface-selected",
        secondary:
          "border-border bg-surface-raised text-text shadow-control hover:border-border-strong hover:bg-surface-hover active:bg-surface-selected",
        ghost:
          "border-transparent bg-transparent text-text-muted hover:bg-surface-hover hover:text-text active:bg-surface-selected",
        danger:
          "border-border bg-surface-raised text-danger shadow-control hover:border-danger/30 hover:bg-danger-soft/50 active:bg-danger-soft",
        destructive:
          "border-transparent bg-danger-strong text-on-status shadow-control hover:bg-danger-strong/90 active:bg-danger-strong/85",
        "danger-solid":
          "border-transparent bg-danger-strong text-on-status shadow-control hover:bg-danger-strong/90 active:bg-danger-strong/85",
        link: "border-transparent text-accent-text underline-offset-4 hover:underline active:scale-100",
      },
      size: {
        default: "h-control-md px-3 text-[13px]",
        sm: "h-control-sm px-2.5 text-xs",
        lg: "h-control-lg px-4 text-sm [&_svg]:size-4",
        icon: "size-control-md p-0",
        "icon-md": "size-control-md p-0",
        "icon-sm": "size-control-sm p-0",
      },
    },
    defaultVariants: {
      variant: "default",
      size: "default",
    },
  },
);

export interface ButtonProps
  extends React.ButtonHTMLAttributes<HTMLButtonElement>, VariantProps<typeof buttonVariants> {
  asChild?: boolean;
  /** Waiting on the action it started: spinner in place of the icon, disabled,
   *  `aria-busy`. Ignored with `asChild` (the child owns its content). */
  loading?: boolean;
}

// While loading, the caller's own icons step aside for the spinner.
const LOADING = "disabled:opacity-80 [&>svg:not([data-spinner])]:hidden";

const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(
  ({ className, variant, size, asChild = false, loading = false, ...props }, ref) => {
    if (asChild) {
      return (
        <Slot className={cn(buttonVariants({ variant, size, className }))} ref={ref} {...props} />
      );
    }
    const { children, disabled, ...rest } = props;
    return (
      <button
        className={cn(buttonVariants({ variant, size, className }), loading && LOADING)}
        ref={ref}
        disabled={disabled || loading}
        aria-busy={loading || undefined}
        {...rest}
      >
        {loading ? <Spinner /> : null}
        {children}
      </button>
    );
  },
);
Button.displayName = "Button";

export { Button, buttonVariants };
