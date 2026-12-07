Title: Mod API: let a mod's own items stack above 99 (count and max_stack_size up to 9,999)

🤖 Agent: Hook request from a port of a NeoForge 1.21.1 mod (Singularity Iteration, mod id `mio_icif`) to Horizon as a native mod.

**What the mod does on NeoForge.** Its coin item stacks to 9,999 in containers and player slots. Four mixins do it:

- `DataComponents.MAX_STACK_SIZE` codec widened from `intRange(1, 99)` to `intRange(1, 9999)`;
- `ItemStack`'s count codec widened the same way, so a stack above 99 saves and loads;
- `Container.getMaxStackSize(ItemStack)` and `Slot.getMaxStackSize(ItemStack)` return more than 99 only for the mod's own large-stack items, and only where the container uses its default limit.

Nothing else stacks higher: vanilla items and other mods' items keep vanilla's limits.

**What Horizon has today (SDK f1bb66f).** `ResourceHandler::set_max_stack_size` takes `1..=99`, and an item's `max_stack_size` follows vanilla's range. A mod can't widen either, and the native route would mean mixins into stack serialization, which is exactly what the API exists to avoid.

**Asked for.** One way for a mod to declare that **its own** item types may stack up to N (N ≤ 9,999), for example a registration call `Registrar::large_stack(item, max)` or a wider range accepted for items in the mod's namespace. The declaration would cover:

1. saving and loading a stack's count and `max_stack_size` above 99 for those items (a world's chunks, player data and block-entity inventories);
2. the default container and slot limits answering the item's own limit for those items, while a container or menu slot that sets a lower limit keeps it;
3. the network form of such a stack (count above 99) to clients that have the mod.

Vanilla items, and items of mods that declare nothing, stay exactly as vanilla. A world opened without the mod would need the same handling as other missing-mod items (`Hooks::mod_mismatch`).

**Why not work around it.** Splitting coins into a balance plus denomination items changes what players see and breaks existing worlds' coin stacks. The port's goal is behaviour that matches the Java mod.

**Where it's used.** The mod's server economy (exchange, shops, bounties) pays and charges in coins. Its worlds saved on NeoForge hold coin stacks of up to 9,999.
