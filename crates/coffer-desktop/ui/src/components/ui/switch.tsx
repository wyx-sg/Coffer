// src/components/ui/switch.tsx
// The on/off switch (Foundations · Selection): 30×18 track, 14px knob, accent only when on.
import * as React from "react";
import * as SwitchPrimitives from "@radix-ui/react-switch";
import { cn } from "@/lib/utils";

// A switch acts now (it saves on toggle); a choice that waits for a button is
// a checkbox. The knob sits 2px inside the track and travels 12px.
const Switch = React.forwardRef<
  React.ElementRef<typeof SwitchPrimitives.Root>,
  React.ComponentPropsWithoutRef<typeof SwitchPrimitives.Root>
>(({ className, ...props }, ref) => (
  <SwitchPrimitives.Root
    className={cn(
      "peer relative inline-flex h-5 w-8 shrink-0 cursor-pointer items-center rounded-full border border-transparent p-[2px]",
      "transition-[background-color,box-shadow,transform] duration-200 ease-out",
      "bg-control-off shadow-[var(--shadow-switch-track)] data-[state=checked]:bg-accent data-[state=checked]:shadow-[var(--shadow-switch-track-on)]",
      "hover:data-[state=unchecked]:bg-control-off-hover hover:data-[state=checked]:bg-accent-hover",
      "active:scale-[0.96]",
      "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-focus-ring focus-visible:ring-offset-2 focus-visible:ring-offset-surface",
      "disabled:cursor-default disabled:opacity-disabled disabled:hover:bg-control-off",
      className,
    )}
    {...props}
    ref={ref}
  >
    <SwitchPrimitives.Thumb
      className={cn(
        "pointer-events-none block size-4 rounded-full bg-knob shadow-knob ring-0",
        "transition-transform duration-200 ease-spring",
        "data-[state=checked]:translate-x-3 data-[state=unchecked]:translate-x-0",
      )}
    />
  </SwitchPrimitives.Root>
));
Switch.displayName = SwitchPrimitives.Root.displayName;

export { Switch };
