import * as Menu from '@radix-ui/react-dropdown-menu'
import { Check } from 'lucide-react'
import * as React from 'react'
import { cn } from '@/lib/utils'

export const DropdownMenu = Menu.Root
export const DropdownMenuTrigger = Menu.Trigger

export const DropdownMenuSeparator = () => <Menu.Separator className="-mx-1 my-1 h-px bg-border" />

export function DropdownMenuContent({ className, ...props }: React.ComponentProps<typeof Menu.Content>) {
  return (
    <Menu.Portal>
      <Menu.Content
        sideOffset={4}
        className={cn('z-50 min-w-40 rounded-md border border-border bg-surface p-1 text-foreground shadow-md', className)}
        {...props}
      />
    </Menu.Portal>
  )
}

const ITEM =
  'relative flex cursor-pointer select-none items-center gap-2 rounded-sm px-2 py-1.5 text-sm outline-none focus:bg-raised data-[disabled]:pointer-events-none data-[disabled]:opacity-50'

export function DropdownMenuItem({ className, ...props }: React.ComponentProps<typeof Menu.Item>) {
  return <Menu.Item className={cn(ITEM, className)} {...props} />
}

export function DropdownMenuCheckboxItem({
  children,
  icon,
  className,
  ...props
}: React.ComponentProps<typeof Menu.CheckboxItem> & { icon?: React.ReactNode }) {
  return (
    <Menu.CheckboxItem className={cn(ITEM, className)} {...props}>
      {icon && <span aria-hidden="true">{icon}</span>}
      <span className="flex-1">{children}</span>
      <Menu.ItemIndicator className="text-accent-ink">
        <Check className="h-4 w-4" aria-hidden="true" />
      </Menu.ItemIndicator>
    </Menu.CheckboxItem>
  )
}
