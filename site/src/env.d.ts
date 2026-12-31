declare module 'virtual:segue-shaders' {
  export const programs: Record<string, string>;
  export const vs: string, vsBlobs: string, overlay: string;
}
declare module 'virtual:segue-looks' {
  export const looks: { style: string; colors: string[]; name: string }[];
}
