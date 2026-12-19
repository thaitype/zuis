/** The first letter of the name. */
export function Avatar({ name }: { name: string }) {
  return (
    <span
      aria-hidden="true"
      className="flex h-[30px] w-[30px] flex-none items-center justify-center rounded-full bg-raised text-xs font-bold text-accent-ink"
    >
      {name.slice(0, 1).toUpperCase()}
    </span>
  )
}
