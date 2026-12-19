/** The first letter of the name. */
export function Avatar({ name }: { name: string }) {
  return (
    <span
      aria-hidden="true"
      className="flex h-8 w-8 flex-none items-center justify-center rounded-full bg-muted text-xs font-semibold text-foreground"
    >
      {name.slice(0, 1).toUpperCase()}
    </span>
  )
}
