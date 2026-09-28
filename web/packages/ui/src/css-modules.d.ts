// CSS Modules 的类型声明（Vite 会把它编译成类名映射对象）
declare module "*.module.css" {
  const classes: Record<string, string>;
  export default classes;
}
