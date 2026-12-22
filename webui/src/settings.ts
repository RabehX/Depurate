import type { DepurateConfig } from "./types";

type Names<T> = keyof T & string;

/** Paths of the settings that hold a `T`, like `feed.hide_mixes` for `boolean`. */
export type PathOf<T> = {
  [Group in Names<DepurateConfig>]: DepurateConfig[Group] extends object
    ? {
        [Name in Names<DepurateConfig[Group]>]: DepurateConfig[Group][Name] extends T ? `${Group}.${Name}` : never;
      }[Names<DepurateConfig[Group]>]
    : never;
}[Names<DepurateConfig>];

export function readSetting<T>(config: DepurateConfig, path: PathOf<T>): T {
  const [group, name] = (path as string).split(".");
  return (config as unknown as Record<string, Record<string, T>>)[group][name];
}

/** A switch: its setting, the key of its title and, if it has one, the key of its subtitle. */
export type SwitchItem = readonly [path: PathOf<boolean>, title: string, subtitle?: string];

/** How many of these are in use, for the number on a closed section. */
export function countOn(config: DepurateConfig, switches: readonly SwitchItem[], ...others: boolean[]): number {
  return [...switches.map(([path]) => readSetting<boolean>(config, path)), ...others].filter(Boolean).length;
}
