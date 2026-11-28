//! Gradle 工程导入。
//!
//! Gradle 的构建脚本是可执行代码，无法静态解析。这里用 `--init-script` 注入一段脚本，
//! 在配置阶段结束时把每个子工程的 source set、编译 classpath 和语言级别写成 JSON。
//! 结果按"构建文件内容的哈希"缓存：构建文件没变时启动不需要调用 Gradle。

use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    process::Command,
};

use base_db::{
    Dependency, DependencyTarget, LibraryData, LibraryId, ModuleData, ModuleId, Scope, SourceRoot,
    SourceRootKind,
};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Deserialize;

const INIT_SCRIPT: &str = r#"
// 由 java-analyzer 注入：导出工程模型，不执行任何构建任务。
// 每个子工程注册一个自己的任务，classpath 在任务执行时解析：Gradle 不允许在别的工程
// （或构建级的回调）里解析一个工程的配置。每个工程写一个 JSON 文件到输出目录。
// 组合构建（includeBuild）里的每个构建和 buildSrc 也会执行这个脚本：根构建的汇总任务依赖
// 被包含构建的汇总任务；buildSrc 的模型在它的 jar 任务（每次构建都会执行）之后导出。
import org.gradle.api.artifacts.component.ModuleComponentIdentifier
import org.gradle.api.artifacts.component.ModuleComponentSelector
import org.gradle.api.artifacts.result.UnresolvedDependencyResult

def javaAnalyzerOutput = new File(System.getProperty('javaAnalyzer.output'))
// 被包含的构建和 buildSrc 的文件名带上构建的路径，排在根构建的工程后面
def javaAnalyzerBuildPath = { g ->
    def names = []
    def current = g
    while (current.parent != null) {
        names.add(0, current.rootProject.name)
        current = current.parent
    }
    names
}
allprojects { p ->
    p.afterEvaluate {
        def sourceSets = p.extensions.findByName('sourceSets')
        def androidExtension = p.extensions.findByName('android')
        // AGP Android projects expose no top-level `sourceSets` (their sources live under
        // the `android` extension), so the vanilla check below would skip the whole module.
        // Keep such projects: the model task has a dedicated AGP branch that reads the
        // boot classpath (android.jar) and the variants' compile classpaths.
        if (sourceSets == null && androidExtension == null) {
            return
        }
        def javaExtension = p.extensions.findByName('java')
        def compileTasks = p.tasks.withType(JavaCompile)
        def projectName = p.name
        def projectDir = p.projectDir.absolutePath
        def buildDir = p.layout.buildDirectory.get().asFile.absolutePath
        def buildPath = javaAnalyzerBuildPath(p.gradle)
        def isBuildSrc = p.gradle.parent != null && p.rootProject.name == 'buildSrc'
            && p.rootProject.projectDir.name == 'buildSrc'
        def localName = p.path == ':' ? 'root' : p.path.substring(1).replace(':', '.')
        def fileName = (buildPath.isEmpty() ? '' : '~' + buildPath.join('~') + '~') + localName + '.json'
        def model = p.tasks.register('javaAnalyzerModel') {
            doLast {
                def sets = []

                // ---- Android (AGP) projects ----
                // AGP has no top-level Java sourceSets, so iterate the Android variants and
                // take the boot classpath (android.jar) plus each variant's javac classpath.
                // This is done here in doLast because AGP populates bootClasspath/variants
                // only once the configuration phase is fully over (afterEvaluate is too early).
                if (androidExtension != null) {
                    def boot = []
                    try { boot = (androidExtension.bootClasspath ?: []).collect { it.absolutePath } } catch (Throwable ignored) {}
                    def srcDirsAll = [] as LinkedHashSet
                    def cpAll = [] as LinkedHashSet
                    def variants = []
                    try { variants = androidExtension.applicationVariants ?: [] } catch (Throwable ignored) {}
                    if (variants.isEmpty()) {
                        try { variants = androidExtension.libraryVariants ?: [] } catch (Throwable ignored) {}
                    }
                    variants.each { v ->
                        try {
                            def jc = v.javaCompileProvider.get()
                            jc.classpath.files.each { cpAll << it.absolutePath }
                            // javac source is a FilteredFileTree; get its srcDirs via the variant's
                            // sourceSets instead, which is stable across AGP versions.
                            v.sourceSets.each { sset ->
                                sset.java.srcDirs.each { srcDirsAll << it.absolutePath }
                            }
                        } catch (Throwable ignored) {
                        }
                    }
                    // Fallback source dirs from the well-known AGP layout when variant sourceSets
                    // did not yield anything.
                    if (srcDirsAll.isEmpty()) {
                        ['src/main/java', 'src/main/kotlin'].each { rel ->
                            def d = new File(p.projectDir, rel)
                            if (d.isDirectory()) srcDirsAll << d.absolutePath
                        }
                    }
                    def agpCp = []
                    boot.each { agpCp << it }
                    cpAll.each { agpCp << it }
                    sets << [
                        name       : 'main',
                        srcDirs    : srcDirsAll.toList(),
                        classpath  : agpCp,
                        outputDirs : [],
                        coordinates: [:],
                        unresolved : [],
                    ]
                }

                sourceSets.each { ss ->
                    def classpath = []
                    def coordinates = [:]
                    def unresolved = []
                    def configuration = p.configurations.findByName(ss.compileClasspathConfigurationName)
                    // 宽松解析：解析不到的依赖（可能是另一个工作区根里的模块）不影响其余的 classpath
                    def lenientFiles = []
                    try {
                        if (configuration != null && configuration.canBeResolved) {
                            configuration.incoming.artifactView { lenient = true }.artifacts.each { a ->
                                def path = a.file.absolutePath
                                lenientFiles << path
                                def id = a.id.componentIdentifier
                                if (id instanceof ModuleComponentIdentifier) {
                                    coordinates[path] = "${id.group}:${id.module}:${id.version}".toString()
                                }
                            }
                            configuration.incoming.resolutionResult.allDependencies.each { d ->
                                if (d instanceof UnresolvedDependencyResult && d.requested instanceof ModuleComponentSelector) {
                                    def coordinate = "${d.requested.group}:${d.requested.module}".toString()
                                    if (!unresolved.contains(coordinate)) {
                                        unresolved << coordinate
                                    }
                                }
                            }
                        }
                    } catch (Throwable ignored) {
                    }
                    try {
                        ss.compileClasspath.files.each { classpath << it.absolutePath }
                    } catch (Throwable ignored) {
                        classpath = lenientFiles
                    }
                    sets << [
                        name       : ss.name,
                        srcDirs    : ss.java.srcDirs.collect { it.absolutePath },
                        classpath  : classpath,
                        outputDirs : ss.output.classesDirs.files.collect { it.absolutePath },
                        coordinates: coordinates,
                        unresolved : unresolved,
                    ]
                }
                def level = null
                try {
                    level = javaExtension?.sourceCompatibility?.majorVersion
                } catch (Throwable ignored) {
                }
                // AGP projects have no `java` extension; fall back to the compile tasks' release
                // (set by compileOptions/JavaVersion) or a sane default for modern Android.
                if (level == null && androidExtension != null) {
                    try {
                        compileTasks.each { task ->
                            def r = task.options.release.getOrNull()
                            if (r != null) { level = r.toString() }
                        }
                    } catch (Throwable ignored) {
                    }
                }
                def preview = false
                def release = null
                def encoding = null
                try {
                    compileTasks.each { task ->
                        if (task.options.compilerArgs.contains('--enable-preview')) {
                            preview = true
                        }
                        // compileJava 的编码优先，没设置时取别的编译任务的
                        try {
                            def e = task.options.encoding
                            if (e instanceof org.gradle.api.provider.Provider) {
                                e = e.getOrNull()
                            }
                            e = e?.toString()
                            if (e != null && (encoding == null || task.name == 'compileJava')) {
                                encoding = e
                            }
                        } catch (Throwable ignored) {
                        }
                        def r = task.options.release.getOrNull()
                        if (r != null && (release == null || r > release)) {
                            release = r
                        }
                    }
                } catch (Throwable ignored) {
                }
                javaAnalyzerOutput.mkdirs()
                new File(javaAnalyzerOutput, fileName).text = groovy.json.JsonOutput.toJson([
                    name         : projectName,
                    group        : p.group?.toString() ?: '',
                    dir          : projectDir,
                    buildDir     : buildDir,
                    build        : buildPath.join(':'),
                    buildSrc     : isBuildSrc,
                    languageLevel: level,
                    preview      : preview,
                    release      : release,
                    encoding     : encoding,
                    sourceSets   : sets,
                ])
            }
        }
        if (isBuildSrc) {
            p.tasks.matching { it.name == 'jar' }.configureEach { finalizedBy model }
        }
    }
}
// 每个构建的根工程上的汇总任务：本构建所有工程的导出任务，加上被包含构建的汇总任务
rootProject { root ->
    root.tasks.register('javaAnalyzerModels') {
        dependsOn root.provider {
            root.allprojects.collect { it.tasks.findByName('javaAnalyzerModel') }.findAll { it != null }
        }
        root.gradle.includedBuilds.each { included ->
            dependsOn included.task(':javaAnalyzerModels')
        }
    }
}
"#;

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
struct GradleSourceSet {
    name: String,
    #[serde(default)]
    src_dirs: Vec<PathBuf>,
    #[serde(default)]
    classpath: Vec<PathBuf>,
    #[serde(default)]
    output_dirs: Vec<PathBuf>,
    /// classpath 里来自仓库的构件 → `group:name:version`
    #[serde(default)]
    coordinates: FxHashMap<PathBuf, String>,
    /// 解析不到的依赖（`group:name`）：可能是另一个工作区根里的模块
    #[serde(default)]
    unresolved: Vec<String>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
struct GradleProject {
    name: String,
    /// `project.group`，没有设置时为空
    #[serde(default)]
    group: String,
    dir: PathBuf,
    build_dir: PathBuf,
    #[serde(default)]
    language_level: Option<String>,
    #[serde(default)]
    preview: bool,
    /// `JavaCompile.options.release`
    #[serde(default)]
    release: Option<u32>,
    /// `JavaCompile.options.encoding`，`compileJava` 的优先
    #[serde(default)]
    encoding: Option<String>,
    #[serde(default)]
    source_sets: Vec<GradleSourceSet>,
    /// buildSrc 构建里的工程：它的类只给构建脚本用
    #[serde(default)]
    build_src: bool,
}

#[derive(Default)]
pub struct GradleImport {
    pub modules: Vec<ModuleData>,
    pub libraries: Vec<LibraryData>,
    pub messages: Vec<String>,
    /// 各模块的 `group` 和 `name`（没有 group 的不算），跨工作区根链接时用
    pub coordinates: Vec<(ModuleId, String, String)>,
    /// 解析不到的依赖
    pub unresolved: Vec<crate::UnresolvedDep>,
}

const BUILD_FILE_NAMES: &[&str] = &[
    "settings.gradle",
    "settings.gradle.kts",
    "build.gradle",
    "build.gradle.kts",
    "gradle.properties",
];

pub fn is_gradle_root(dir: &Path) -> bool {
    [
        "settings.gradle",
        "settings.gradle.kts",
        "build.gradle",
        "build.gradle.kts",
    ]
    .iter()
    .any(|name| dir.join(name).is_file())
}

/// `settings.gradle(.kts)` 里 `includeBuild("../lib")` / `includeBuild '../lib'` 引入的构建目录。
/// 只认字面量路径；用来监视被包含构建的构建文件。
pub fn included_builds(root: &Path) -> Vec<PathBuf> {
    let mut res = Vec::new();
    for name in ["settings.gradle", "settings.gradle.kts"] {
        let Ok(text) = std::fs::read_to_string(root.join(name)) else {
            continue;
        };
        let mut rest = text.as_str();
        while let Some(idx) = rest.find("includeBuild") {
            rest = &rest[idx + "includeBuild".len()..];
            // 关键字后面紧跟的第一个字符串字面量
            let arg = rest.trim_start().trim_start_matches('(').trim_start();
            let Some(quote) = arg.chars().next().filter(|c| *c == '"' || *c == '\'') else {
                continue;
            };
            let Some(end) = arg[1..].find(quote) else {
                continue;
            };
            let Ok(dir) = crate::canonicalize(&root.join(&arg[1..1 + end])) else {
                continue;
            };
            if dir.is_dir() && !res.contains(&dir) {
                res.push(dir);
            }
        }
    }
    res
}

/// 所有可能影响工程模型的构建文件（根目录和两层以内的子目录，外加版本目录和被包含构建的构建文件）。
pub fn build_files(root: &Path) -> Vec<PathBuf> {
    let mut out = own_build_files(root);
    let canonical_root = crate::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    for included in included_builds(root) {
        // 在根目录里面的已经算过了
        if !included.starts_with(&canonical_root) {
            out.extend(own_build_files(&included));
        }
    }
    out.sort();
    out.dedup();
    out
}

fn own_build_files(root: &Path) -> Vec<PathBuf> {
    fn visit(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        for name in BUILD_FILE_NAMES {
            let path = dir.join(name);
            if path.is_file() {
                out.push(path);
            }
        }
        if depth == 0 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if path.is_dir() && !name.starts_with('.') && name != "build" && name != "node_modules"
            {
                visit(&path, depth - 1, out);
            }
        }
    }
    let mut out = Vec::new();
    visit(root, 2, &mut out);
    let catalog = root.join("gradle/libs.versions.toml");
    if catalog.is_file() {
        out.push(catalog);
    }
    let wrapper = root.join("gradle/wrapper/gradle-wrapper.properties");
    if wrapper.is_file() {
        out.push(wrapper);
    }
    out.sort();
    out
}

fn cache_key(root: &Path) -> u64 {
    let mut hasher = DefaultHasher::new();
    root.hash(&mut hasher);
    INIT_SCRIPT.hash(&mut hasher);
    for file in build_files(root) {
        file.hash(&mut hasher);
        if let Ok(content) = std::fs::read(&file) {
            content.hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn cache_dir() -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join("java-analyzer").join("gradle"))
}

/// 运行 Gradle 导出模型，返回 JSON 文本（各工程的模型组成的数组）。
fn run_gradle(root: &Path) -> Result<String, String> {
    let tmp = std::env::temp_dir();
    let pid = std::process::id();
    let script = tmp.join(format!("java-analyzer-init-{pid}.gradle"));
    let output = tmp.join(format!("java-analyzer-model-{pid}"));
    let _ = std::fs::remove_dir_all(&output);
    std::fs::write(&script, INIT_SCRIPT).map_err(|e| {
        base_db::tr!(
            "写入 init script 失败: {e}",
            "Failed to write the init script: {e}"
        )
    })?;

    let wrapper = root.join(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "gradlew"
    });
    let program = if wrapper.is_file() {
        wrapper
    } else {
        PathBuf::from("gradle")
    };
    let mut attempt = 1;
    let result = loop {
        let result = run_export(&program, root, &script, &output);
        match &result {
            Ok(out)
                if !out.status.success()
                    && attempt < WRAPPER_LOCK_ATTEMPTS
                    && waited_for_wrapper_lock(&String::from_utf8_lossy(&out.stderr)) =>
            {
                attempt += 1;
            }
            _ => break result,
        }
    };
    let _ = std::fs::remove_file(&script);

    let result = result.map_err(|e| {
        base_db::tr!(
            "无法启动 {}: {e}",
            "Failed to start {}: {e}",
            program.display()
        )
    })?;
    if !result.status.success() {
        let _ = std::fs::remove_dir_all(&output);
        let stderr = String::from_utf8_lossy(&result.stderr);
        let tail: Vec<&str> = stderr.lines().rev().take(15).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        return Err(base_db::tr!(
            "Gradle 导入失败:\n{}",
            "Gradle import failed:\n{}",
            tail.join("\n")
        ));
    }
    let json = read_model_dir(&output).map_err(|e| {
        base_db::tr!(
            "读取导出的模型失败: {e}",
            "Failed to read the exported model: {e}"
        )
    });
    let _ = std::fs::remove_dir_all(&output);
    json
}

/// 另一个进程（IDE 的构建同步、终端里的 `./gradlew`）正在下载同一个 wrapper 发行包时，
/// wrapper 等独占锁 120 秒后放弃。首次下载慢时这只说明要再等，不是导入失败。
const WRAPPER_LOCK_ATTEMPTS: u32 = 5;

fn waited_for_wrapper_lock(stderr: &str) -> bool {
    stderr.contains("waiting for exclusive access to file") && stderr.contains("org.gradle.wrapper")
}

fn run_export(
    program: &Path,
    root: &Path,
    script: &Path,
    output: &Path,
) -> std::io::Result<std::process::Output> {
    let _ = std::fs::remove_dir_all(output);
    Command::new(program)
        .current_dir(root)
        .arg("--init-script")
        .arg(script)
        .arg(format!("-DjavaAnalyzer.output={}", output.display()))
        // 导出任务在执行时读工程模型，和配置缓存不兼容；旧版本 Gradle 不认识的系统属性会被忽略
        .arg("-Dorg.gradle.configuration-cache=false")
        .arg("-Dorg.gradle.unsafe.configuration-cache=false")
        .args(["-q", "--console=plain", ":javaAnalyzerModels"])
        .output()
}

/// 输出目录里每个工程一个 JSON 对象，按文件名排序后拼成一个数组。
fn read_model_dir(dir: &Path) -> std::io::Result<String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    let mut parts = Vec::with_capacity(files.len());
    for file in files {
        parts.push(std::fs::read_to_string(file)?);
    }
    Ok(format!("[{}]", parts.join(",")))
}

/// Gradle 缓存里与 jar 相邻的 sources jar：
/// `files-2.1/<group>/<name>/<version>/<hash>/<name>-<version>.jar`，sources 在另一个 hash 目录下。
fn find_sources_jar(jar: &Path) -> Option<PathBuf> {
    let stem = jar.file_stem()?.to_string_lossy().into_owned();
    let version_dir = jar.parent()?.parent()?;
    let wanted = format!("{stem}-sources.jar");
    for hash_dir in std::fs::read_dir(version_dir).ok()?.flatten() {
        let candidate = hash_dir.path().join(&wanted);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Gradle 缓存里的 jar 的坐标：`files-2.1/<group>/<name>/<version>/<hash>/<file>.jar`。
fn cache_coordinates(jar: &Path) -> Option<String> {
    let mut parts = jar.iter().rev().skip(2).take(3);
    let version = parts.next()?.to_str()?;
    let name = parts.next()?.to_str()?;
    let group = parts.next()?.to_str()?;
    let in_cache = jar.iter().rev().nth(5).is_some_and(|p| p == "files-2.1");
    in_cache.then(|| format!("{group}:{name}:{version}"))
}

enum TestOutput {
    No,
    Yes,
    Maybe,
}

/// 工程里按测试代码处理的源码集（下标）：名字里带 test 的（如 `test`、`testFixtures`），
/// 以及 `main` 之外、编译 classpath 里直接或间接包含它们独有输出目录的源码集（如 `jmh`、
/// 依赖 `bench` 的 `perf`）。仍归主代码的源码集共用的输出目录不算测试证据。
fn test_source_sets(project: &GradleProject) -> FxHashSet<usize> {
    let sets = &project.source_sets;
    let mut found: FxHashSet<usize> = (0..sets.len())
        .filter(|&i| sets[i].name.to_lowercase().contains("test"))
        .collect();
    loop {
        let non_test_outputs: FxHashSet<&Path> = (0..sets.len())
            .filter(|i| !found.contains(i))
            .flat_map(|i| sets[i].output_dirs.iter().map(PathBuf::as_path))
            .collect();
        let test_outputs: FxHashSet<&Path> = found
            .iter()
            .flat_map(|&i| sets[i].output_dirs.iter().map(PathBuf::as_path))
            .filter(|dir| !non_test_outputs.contains(dir))
            .collect();
        let newly_found: Vec<usize> = (0..sets.len())
            .filter(|&i| sets[i].name != "main" && !found.contains(&i))
            .filter(|&i| {
                sets[i]
                    .classpath
                    .iter()
                    .any(|entry| test_outputs.contains(entry.as_path()))
            })
            .collect();
        if newly_found.is_empty() {
            return found;
        }
        found.extend(newly_found);
    }
}

/// classpath 里指向工程 `project` 产物的条目是不是它的测试代码：测试类源码集
/// （见 [`test_source_sets`]）的输出目录是；名字里带 test 的 jar，或者工程里有名字不带
/// test 但被归为测试代码的源码集时打包出的 jar，可能是。
fn test_output(project: &GradleProject, test_sets: &FxHashSet<usize>, entry: &Path) -> TestOutput {
    let mut in_main = false;
    let mut in_test = false;
    for (i, set) in project.source_sets.iter().enumerate() {
        if set.output_dirs.iter().any(|d| d == entry) {
            if test_sets.contains(&i) {
                in_test = true;
            } else {
                in_main = true;
            }
        }
    }
    match (in_main, in_test) {
        (true, true) => return TestOutput::Maybe,
        (false, true) => return TestOutput::Yes,
        (true, false) => return TestOutput::No,
        (false, false) => {}
    }
    let is_jar = entry.extension().is_some_and(|ext| ext == "jar");
    let test_jar = is_jar
        && entry
            .file_stem()
            .is_some_and(|stem| stem.to_string_lossy().to_lowercase().contains("test"));
    let has_reclassified_test_set = is_jar
        && test_sets
            .iter()
            .any(|&i| !project.source_sets[i].name.to_lowercase().contains("test"));
    if test_jar || has_reclassified_test_set {
        TestOutput::Maybe
    } else {
        TestOutput::No
    }
}

fn convert(projects: Vec<GradleProject>) -> GradleImport {
    let mut import = GradleImport::default();
    let mut library_ids: FxHashMap<PathBuf, LibraryId> = FxHashMap::default();

    // 先排好模块下标，classpath 里指向别的子工程产物的条目要转成模块依赖
    let project_ids: Vec<ModuleId> = (0..projects.len()).map(|i| ModuleId(i as u32)).collect();
    let owner_of = |path: &Path| -> Option<ModuleId> {
        projects
            .iter()
            .zip(&project_ids)
            .find(|(p, _)| path.starts_with(&p.build_dir))
            .map(|(_, id)| *id)
    };
    let test_sets: Vec<FxHashSet<usize>> = projects.iter().map(test_source_sets).collect();

    for (idx, project) in projects.iter().enumerate() {
        let mut source_roots = Vec::new();
        let mut output_dirs: Vec<SourceRoot> = Vec::new();
        let mut dependencies: Vec<Dependency> = Vec::new();

        for (set_idx, set) in project.source_sets.iter().enumerate() {
            let is_test = test_sets[idx].contains(&set_idx);
            let kind = if is_test {
                SourceRootKind::Test
            } else {
                SourceRootKind::Main
            };
            for dir in &set.output_dirs {
                // 共用输出目录时只要有主代码源码集产出到那里就保持 Main
                match output_dirs.iter_mut().find(|d| &d.path == dir) {
                    Some(existing) if kind == SourceRootKind::Main => existing.kind = kind,
                    Some(_) => {}
                    None => output_dirs.push(SourceRoot {
                        path: dir.clone(),
                        kind,
                    }),
                }
            }
            for dir in &set.src_dirs {
                if dir.is_dir() {
                    let kind = if dir.starts_with(&project.build_dir) {
                        SourceRootKind::Generated
                    } else {
                        kind
                    };
                    // 几个源码集共用同一个目录时（如排在 main 前面的 bench 与 main 共用目录），
                    // 只要有主代码源码集在编译它就保持 Main
                    match source_roots
                        .iter_mut()
                        .find(|r: &&mut SourceRoot| &r.path == dir)
                    {
                        Some(existing) if kind == SourceRootKind::Main => existing.kind = kind,
                        Some(_) => {}
                        None => source_roots.push(SourceRoot {
                            path: dir.clone(),
                            kind,
                        }),
                    }
                }
            }
            let scope = if is_test { Scope::Test } else { Scope::Compile };
            for entry in &set.classpath {
                // 本工程自己的输出目录（test 依赖 main）不算依赖
                if set.output_dirs.contains(entry) || entry.starts_with(&project.build_dir) {
                    continue;
                }
                let targets: Vec<DependencyTarget> = match owner_of(entry) {
                    Some(module) if module == project_ids[idx] => continue,
                    Some(module) => match test_output(
                        &projects[module.0 as usize],
                        &test_sets[module.0 as usize],
                        entry,
                    ) {
                        TestOutput::No => vec![DependencyTarget::Module(module)],
                        TestOutput::Yes => vec![DependencyTarget::ModuleTests(module)],
                        // 名字里带 test 的 jar 分不清是测试代码还是主代码，两样都算
                        TestOutput::Maybe => vec![
                            DependencyTarget::Module(module),
                            DependencyTarget::ModuleTests(module),
                        ],
                    },
                    None => {
                        if !entry.is_file() {
                            continue;
                        }
                        let id = *library_ids.entry(entry.clone()).or_insert_with(|| {
                            // 有坐标的构件按 `group:name:version` 命名，和 Maven 导入的一致
                            let name = set
                                .coordinates
                                .get(entry)
                                .cloned()
                                .or_else(|| cache_coordinates(entry))
                                .unwrap_or_else(|| {
                                    entry
                                        .file_name()
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .unwrap_or_default()
                                });
                            import.libraries.push(LibraryData {
                                name,
                                jar: entry.clone(),
                                sources: find_sources_jar(entry),
                            });
                            LibraryId((import.libraries.len() - 1) as u32)
                        });
                        vec![DependencyTarget::Library(id)]
                    }
                };
                for target in targets {
                    // 同一个依赖同时出现在 main 和 test 里时保留 Compile
                    match dependencies.iter_mut().find(|d| d.target == target) {
                        Some(existing) => {
                            if scope == Scope::Compile {
                                existing.scope = Scope::Compile;
                            }
                        }
                        None => dependencies.push(Dependency { target, scope }),
                    }
                }
            }
            for coordinate in &set.unresolved {
                let Some((group, artifact)) = coordinate.split_once(':') else {
                    continue;
                };
                let module = project_ids[idx];
                match import
                    .unresolved
                    .iter_mut()
                    .find(|d| d.module == module && d.group == group && d.artifact == artifact)
                {
                    Some(existing) => {
                        if scope == Scope::Compile {
                            existing.scope = Scope::Compile;
                        }
                    }
                    None => import.unresolved.push(crate::UnresolvedDep {
                        module,
                        group: group.to_owned(),
                        artifact: artifact.to_owned(),
                        scope,
                    }),
                }
            }
        }

        // 注解处理器生成的源码目录
        for generated in [
            "generated/sources/annotationProcessor/java/main",
            "generated/sources/annotationProcessor/java/test",
        ] {
            let dir = project.build_dir.join(generated);
            if dir.is_dir() && !source_roots.iter().any(|r| r.path == dir) {
                source_roots.push(SourceRoot {
                    path: dir,
                    kind: SourceRootKind::Generated,
                });
            }
        }

        if !project.group.is_empty() && !project.build_src {
            import.coordinates.push((
                project_ids[idx],
                project.group.clone(),
                project.name.clone(),
            ));
        }
        import.modules.push(ModuleData {
            name: project.name.clone(),
            root: project.dir.clone(),
            source_roots,
            language_level: project
                .language_level
                .as_deref()
                .and_then(crate::jdk::parse_feature_version),
            api_release: project.release,
            test_language_level: None,
            preview: project.preview,
            dependencies,
            output_dirs,
            encoding: project.encoding.clone().filter(|e| !e.trim().is_empty()),
            transitive_dependencies: false,
        });
    }
    import
}

/// `root` 处的 Gradle 工程当前对应的缓存文件。构建文件的内容变了，路径也会变。
/// 也用于测试：预先写入导出的模型，就能在不运行 Gradle 的情况下导入。
pub fn cache_file(root: &Path) -> Option<PathBuf> {
    cache_dir().map(|dir| dir.join(format!("{:016x}.json", cache_key(root))))
}

/// 导入 Gradle 工程。`allow_run` 为假时只使用缓存，不调用 Gradle。
pub fn import(root: &Path, allow_run: bool) -> Option<GradleImport> {
    let cache_file = cache_file(root);

    let cached = cache_file
        .as_ref()
        .and_then(|path| std::fs::read_to_string(path).ok());
    let (json, from_cache) = match cached {
        Some(json) => (json, true),
        None if allow_run => match run_gradle(root) {
            Ok(json) => (json, false),
            Err(message) => {
                return Some(GradleImport {
                    messages: vec![message],
                    ..GradleImport::default()
                })
            }
        },
        None => return None,
    };

    let projects: Vec<GradleProject> = match serde_json::from_str(&json) {
        Ok(projects) => projects,
        Err(err) => {
            if let Some(path) = &cache_file {
                let _ = std::fs::remove_file(path);
            }
            return Some(GradleImport {
                messages: vec![base_db::tr!(
                    "无法解析 Gradle 导出的模型: {err}",
                    "Cannot parse the model exported by Gradle: {err}"
                )],
                ..GradleImport::default()
            });
        }
    };

    if !from_cache {
        if let Some(path) = &cache_file {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, &json);
        }
    }
    Some(convert(projects))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapper_lock_timeout_is_recognised() {
        let stderr = "Exception in thread \"main\" java.lang.RuntimeException: Timeout of 120000 reached waiting for exclusive access to file: /home/u/.gradle/wrapper/dists/gradle-9.9.1-bin/x/gradle-9.9.1-bin.zip\n\tat org.gradle.internal.file.locking.ExclusiveFileAccessManager.access(SourceFile:3)\n\tat org.gradle.wrapper.Install.createDist(SourceFile:21)\n";
        assert!(waited_for_wrapper_lock(stderr));
        assert!(!waited_for_wrapper_lock("FAILURE: Build failed with an exception.\n* What went wrong:\nCould not resolve all dependencies"));
    }

    #[test]
    fn model_files_are_joined_into_one_array() {
        let dir = std::env::temp_dir().join(format!("ja-gradle-model-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("core.json"),
            r#"{"name":"core","dir":"/p/core","buildDir":"/p/core/build"}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("app.json"),
            r#"{"name":"app","dir":"/p/app","buildDir":"/p/app/build"}"#,
        )
        .unwrap();
        std::fs::write(dir.join("ignored.txt"), "x").unwrap();
        let json = read_model_dir(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let projects: Vec<GradleProject> = serde_json::from_str(&json).unwrap();
        let names: Vec<&str> = projects.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["app", "core"]);
    }

    #[test]
    fn converts_exported_model() {
        let json = r#"[
            {"name":"app","dir":"/w/app","buildDir":"/w/app/build","languageLevel":"17",
             "encoding":"UTF-8",
             "sourceSets":[{"name":"main","srcDirs":["/w/app/src/main/java"],
                            "classpath":["/w/lib/build/libs/lib.jar"],"outputDirs":[]}]},
            {"name":"lib","dir":"/w/lib","buildDir":"/w/lib/build","languageLevel":null,"sourceSets":[]}
        ]"#;
        let projects: Vec<GradleProject> = serde_json::from_str(json).unwrap();
        let import = convert(projects);
        assert_eq!(import.modules.len(), 2);
        assert_eq!(import.modules[0].language_level, Some(17));
        assert_eq!(import.modules[0].encoding.as_deref(), Some("UTF-8"));
        assert_eq!(import.modules[1].encoding, None);
        assert_eq!(
            import.modules[0].dependencies,
            vec![Dependency {
                target: DependencyTarget::Module(ModuleId(1)),
                scope: Scope::Compile
            }]
        );
        assert!(import.libraries.is_empty());
    }

    #[test]
    fn test_outputs_of_other_projects_are_module_tests() {
        let json = r#"[
            {"name":"app","dir":"/w/app","buildDir":"/w/app/build","sourceSets":[
                {"name":"main","srcDirs":[],"classpath":["/w/core/build/classes/java/main"],
                 "outputDirs":["/w/app/build/classes/java/main"]},
                {"name":"test","srcDirs":[],"classpath":[
                    "/w/app/build/classes/java/main",
                    "/w/core/build/classes/java/main",
                    "/w/core/build/classes/java/testFixtures",
                    "/w/kit/build/libs/kit-test-utils.jar"],
                 "outputDirs":["/w/app/build/classes/java/test"]}]},
            {"name":"core","dir":"/w/core","buildDir":"/w/core/build","sourceSets":[
                {"name":"main","srcDirs":[],"classpath":[],"outputDirs":["/w/core/build/classes/java/main"]},
                {"name":"testFixtures","srcDirs":[],"classpath":[],
                 "outputDirs":["/w/core/build/classes/java/testFixtures"]}]},
            {"name":"kit","dir":"/w/kit","buildDir":"/w/kit/build","sourceSets":[]}
        ]"#;
        let projects: Vec<GradleProject> = serde_json::from_str(json).unwrap();
        let import = convert(projects);
        let dep = |target, scope| Dependency { target, scope };
        assert_eq!(
            import.modules[0].dependencies,
            vec![
                dep(DependencyTarget::Module(ModuleId(1)), Scope::Compile),
                dep(DependencyTarget::ModuleTests(ModuleId(1)), Scope::Test),
                // 名字里带 test 的 jar 分不清，主代码和测试代码都算
                dep(DependencyTarget::Module(ModuleId(2)), Scope::Test),
                dep(DependencyTarget::ModuleTests(ModuleId(2)), Scope::Test),
            ]
        );
    }

    /// 名字里不带 test 的自定义源码集：只有编译 classpath 里包含本工程测试源码集输出目录时
    /// （例如依赖 test 或 testFixtures 的 jmh）才按测试代码处理；其余（如 java9、javaPoet）
    /// 保持和主代码一致。
    #[test]
    fn custom_source_set_using_test_output_counts_as_test() {
        let dir = std::env::temp_dir().join(format!("ja-gradle-test-dep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let touch = |relative: &str| crate::runtime::tests::touch(&dir, relative);
        let [main, test, fixtures, jmh, bench, java9, javapoet] = [
            "main",
            "test",
            "testFixtures",
            "jmh",
            "bench",
            "java9",
            "javaPoet",
        ]
        .map(|s| touch(&format!("app/build/classes/java/{s}/")));
        let [main_src, test_src, fixtures_src, jmh_src, bench_src, java9_src, javapoet_src] = [
            "src/main/java/",
            "src/test/java/",
            "src/testFixtures/java/",
            "src/jmh/java/",
            "src/bench/java/",
            "src/main/java9/",
            "src/javaPoet/java/",
        ]
        .map(|s| touch(&format!("app/{s}")));
        let guava = touch("cache/guava-33.0.jar");
        let junit = touch("cache/junit-5.10.jar");
        let jmh_core = touch("cache/jmh-core-1.37.jar");
        let javapoet_jar = touch("cache/javapoet-1.13.jar");
        let json = serde_json::json!([
            {"name": "app", "dir": dir.join("app"), "buildDir": dir.join("app/build"), "sourceSets": [
                {"name": "main", "srcDirs": [main_src], "outputDirs": [main], "classpath": [guava]},
                {"name": "test", "srcDirs": [test_src], "outputDirs": [test],
                 "classpath": [main, fixtures, guava, junit]},
                {"name": "testFixtures", "srcDirs": [fixtures_src], "outputDirs": [fixtures],
                 "classpath": [main, guava]},
                {"name": "jmh", "srcDirs": [jmh_src], "outputDirs": [jmh],
                 "classpath": [main, test, guava, junit, jmh_core]},
                {"name": "bench", "srcDirs": [bench_src], "outputDirs": [bench],
                 "classpath": [main, fixtures, guava]},
                {"name": "java9", "srcDirs": [java9_src], "outputDirs": [java9],
                 "classpath": [main, guava]},
                {"name": "javaPoet", "srcDirs": [javapoet_src], "outputDirs": [javapoet],
                 "classpath": [guava, javapoet_jar]}]},
            {"name": "consumer", "dir": dir.join("consumer"), "buildDir": dir.join("consumer/build"),
             "sourceSets": [
                {"name": "test", "srcDirs": [], "outputDirs": [],
                 "classpath": [jmh, java9]}]}
        ]);
        let import = convert(serde_json::from_value(json).unwrap());
        let app = &import.modules[0];
        let kinds = |roots: &[SourceRoot]| -> Vec<(PathBuf, SourceRootKind)> {
            roots.iter().map(|r| (r.path.clone(), r.kind)).collect()
        };
        use SourceRootKind::{Main, Test};
        assert_eq!(
            kinds(&app.source_roots),
            [
                (main_src, Main),
                (test_src, Test),
                (fixtures_src, Test),
                (jmh_src, Test),
                (bench_src, Test),
                (java9_src, Main),
                (javapoet_src, Main),
            ]
        );
        assert_eq!(
            kinds(&app.output_dirs),
            [
                (main.clone(), Main),
                (test.clone(), Test),
                (fixtures.clone(), Test),
                (jmh.clone(), Test),
                (bench.clone(), Test),
                (java9.clone(), Main),
                (javapoet.clone(), Main),
            ]
        );
        let scope_of = |jar: &Path| {
            let id = import.libraries.iter().position(|l| l.jar == jar).unwrap();
            app.dependencies
                .iter()
                .find(|d| d.target == DependencyTarget::Library(LibraryId(id as u32)))
                .unwrap()
                .scope
        };
        assert_eq!(scope_of(&guava), Scope::Compile);
        assert_eq!(scope_of(&javapoet_jar), Scope::Compile);
        assert_eq!(scope_of(&junit), Scope::Test);
        assert_eq!(scope_of(&jmh_core), Scope::Test);

        // 别的工程引用 jmh 输出时按 ModuleTests，引用 java9 输出时仍按 Module
        assert_eq!(
            import.modules[1].dependencies,
            vec![
                Dependency {
                    target: DependencyTarget::ModuleTests(ModuleId(0)),
                    scope: Scope::Test,
                },
                Dependency {
                    target: DependencyTarget::Module(ModuleId(0)),
                    scope: Scope::Test,
                },
            ]
        );

        let graph = base_db::ProjectGraph {
            modules: import.modules,
            libraries: import.libraries,
            jdk: None,
        };
        let runtime = crate::runtime_class_path(&graph, ModuleId(0), false);
        assert_eq!(
            runtime.output_dirs,
            [main.clone(), java9.clone(), javapoet.clone()]
        );
        let test_runtime = crate::runtime_class_path(&graph, ModuleId(0), true);
        assert_eq!(
            test_runtime.output_dirs,
            [test, fixtures, jmh, bench, main, java9, javapoet]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 链式依赖：`perf` 依赖 `bench`，`bench` 依赖 `test`（即使 `perf` 排在前面），
    /// 两者都要算测试代码，否则 `perf` 看不到 `bench` 里的类。
    #[test]
    fn transitive_test_output_dependency_counts_as_test() {
        let dir = std::env::temp_dir().join(format!("ja-gradle-trans-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let touch = |relative: &str| crate::runtime::tests::touch(&dir, relative);
        let [main, test, bench, perf] =
            ["main", "test", "bench", "perf"].map(|s| touch(&format!("build/classes/java/{s}/")));
        let [main_src, test_src, bench_src, perf_src] =
            ["main", "test", "bench", "perf"].map(|s| touch(&format!("src/{s}/java/")));
        let json = serde_json::json!([
            {"name": "app", "dir": dir, "buildDir": dir.join("build"), "sourceSets": [
                {"name": "perf", "srcDirs": [perf_src], "outputDirs": [perf],
                 "classpath": [main, bench]},
                {"name": "bench", "srcDirs": [bench_src], "outputDirs": [bench],
                 "classpath": [main, test]},
                {"name": "main", "srcDirs": [main_src], "outputDirs": [main], "classpath": []},
                {"name": "test", "srcDirs": [test_src], "outputDirs": [test],
                 "classpath": [main]}]}
        ]);
        let import = convert(serde_json::from_value(json).unwrap());
        let graph = base_db::ProjectGraph {
            modules: import.modules,
            libraries: import.libraries,
            jdk: None,
        };
        assert_eq!(
            graph
                .source_root_of(&bench_src.join("app/Bench.java"))
                .unwrap()
                .1
                .kind,
            SourceRootKind::Test
        );
        assert_eq!(
            graph
                .source_root_of(&perf_src.join("app/Perf.java"))
                .unwrap()
                .1
                .kind,
            SourceRootKind::Test
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `bench`（排在 `main` 前面，因依赖 `test` 被归为测试代码）和 `main` 共用 `src/shared/java`：
    /// 共用目录必须保持 `Main`，否则 `main` 看不到自己编译的类。
    #[test]
    fn shared_source_dir_with_reclassified_test_set_stays_main() {
        let dir = std::env::temp_dir().join(format!("ja-gradle-shsrc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let touch = |relative: &str| crate::runtime::tests::touch(&dir, relative);
        let [main, test, bench] =
            ["main", "test", "bench"].map(|s| touch(&format!("build/classes/java/{s}/")));
        let [main_src, test_src, bench_src, shared_src] =
            ["main", "test", "bench", "shared"].map(|s| touch(&format!("src/{s}/java/")));
        let json = serde_json::json!([
            {"name": "app", "dir": dir, "buildDir": dir.join("build"), "sourceSets": [
                {"name": "bench", "srcDirs": [bench_src, shared_src], "outputDirs": [bench],
                 "classpath": [main, test]},
                {"name": "main", "srcDirs": [main_src, shared_src], "outputDirs": [main],
                 "classpath": []},
                {"name": "test", "srcDirs": [test_src], "outputDirs": [test],
                 "classpath": [main]}]}
        ]);
        let import = convert(serde_json::from_value(json).unwrap());
        let graph = base_db::ProjectGraph {
            modules: import.modules,
            libraries: import.libraries,
            jdk: None,
        };
        assert_eq!(
            graph
                .source_root_of(&shared_src.join("app/Shared.java"))
                .unwrap()
                .1
                .kind,
            SourceRootKind::Main
        );
        assert_eq!(
            graph
                .source_root_of(&bench_src.join("app/Bench.java"))
                .unwrap()
                .1
                .kind,
            SourceRootKind::Test
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `test.output.classesDirs.from(main.output.classesDirs)` 让 `test` 和 `main` 共用输出目录：
    /// 这个共用目录不算测试证据，只依赖 `main` 输出的 `extra` 仍保持主代码并留在主运行类路径里。
    #[test]
    fn shared_output_dir_with_main_does_not_mark_consumers_as_test() {
        let dir = std::env::temp_dir().join(format!("ja-gradle-shout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let touch = |relative: &str| crate::runtime::tests::touch(&dir, relative);
        let [main, test, extra] =
            ["main", "test", "extra"].map(|s| touch(&format!("build/classes/java/{s}/")));
        let [main_src, test_src, extra_src] =
            ["main", "test", "extra"].map(|s| touch(&format!("src/{s}/java/")));
        let json = serde_json::json!([
            {"name": "app", "dir": dir, "buildDir": dir.join("build"), "sourceSets": [
                {"name": "extra", "srcDirs": [extra_src], "outputDirs": [extra],
                 "classpath": [main]},
                {"name": "test", "srcDirs": [test_src], "outputDirs": [test, main],
                 "classpath": [main]},
                {"name": "main", "srcDirs": [main_src], "outputDirs": [main], "classpath": []}]}
        ]);
        let import = convert(serde_json::from_value(json).unwrap());
        let graph = base_db::ProjectGraph {
            modules: import.modules,
            libraries: import.libraries,
            jdk: None,
        };
        assert_eq!(
            graph
                .source_root_of(&extra_src.join("app/Extra.java"))
                .unwrap()
                .1
                .kind,
            SourceRootKind::Main
        );
        let runtime = crate::runtime_class_path(&graph, ModuleId(0), false);
        assert_eq!(runtime.output_dirs, [extra, main]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 跨工程依赖打包了新归为测试代码的自定义源码集的 jar（文件名不带 test，如 `lib-bench.jar`）：
    /// 同时保留 `Module` 和 `ModuleTests`，让消费方仍能解析 `Bench`；没有此类源码集的工程照旧只给 `Module`。
    #[test]
    fn cross_project_jar_from_project_with_reclassified_test_set_keeps_both_targets() {
        let json = r#"[
            {"name":"consumer","dir":"/w/consumer","buildDir":"/w/consumer/build","sourceSets":[
                {"name":"main","srcDirs":[],"classpath":[
                    "/w/lib/build/libs/lib-bench.jar",
                    "/w/plain/build/libs/plain.jar"],
                 "outputDirs":["/w/consumer/build/classes/java/main"]}]},
            {"name":"lib","dir":"/w/lib","buildDir":"/w/lib/build","sourceSets":[
                {"name":"main","srcDirs":[],"classpath":[],"outputDirs":["/w/lib/build/classes/java/main"]},
                {"name":"test","srcDirs":[],"classpath":["/w/lib/build/classes/java/main"],
                 "outputDirs":["/w/lib/build/classes/java/test"]},
                {"name":"bench","srcDirs":[],"classpath":[
                    "/w/lib/build/classes/java/main",
                    "/w/lib/build/classes/java/test"],
                 "outputDirs":["/w/lib/build/classes/java/bench"]}]},
            {"name":"plain","dir":"/w/plain","buildDir":"/w/plain/build","sourceSets":[
                {"name":"main","srcDirs":[],"classpath":[],"outputDirs":["/w/plain/build/classes/java/main"]},
                {"name":"test","srcDirs":[],"classpath":["/w/plain/build/classes/java/main"],
                 "outputDirs":["/w/plain/build/classes/java/test"]}]}
        ]"#;
        let import = convert(serde_json::from_str(json).unwrap());
        let dep = |target, scope| Dependency { target, scope };
        assert_eq!(
            import.modules[0].dependencies,
            vec![
                dep(DependencyTarget::Module(ModuleId(1)), Scope::Compile),
                dep(DependencyTarget::ModuleTests(ModuleId(1)), Scope::Compile),
                dep(DependencyTarget::Module(ModuleId(2)), Scope::Compile),
            ]
        );
    }

    /// 组合构建里的模块：运行 / 测试类路径跨构建取依赖模块的输出目录和 jar。
    #[test]
    fn runtime_class_path_across_included_builds() {
        let dir = std::env::temp_dir().join(format!("ja-gradle-runtime-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let touch = |relative: &str| crate::runtime::tests::touch(&dir, relative);
        let app_main = touch("app/build/classes/java/main/");
        let app_test = touch("app/build/classes/java/test/");
        let common = touch("platform/common/build/classes/java/main/");
        let testkit = touch("platform/testkit/build/classes/java/main/");
        let gson = touch("cache/gson-2.11.0.jar");
        let guava = touch("cache/guava-33.0.jar");
        let junit = touch("cache/junit-5.10.jar");
        let json = serde_json::json!([
            {"name": "app", "dir": dir.join("app"), "buildDir": dir.join("app/build"), "sourceSets": [
                {"name": "main", "outputDirs": [app_main], "classpath": [common, gson]},
                {"name": "test", "outputDirs": [app_test], "classpath": [app_main, testkit, common, gson, junit]}]},
            {"name": "common", "dir": dir.join("platform/common"), "buildDir": dir.join("platform/common/build"),
             "sourceSets": [{"name": "main", "outputDirs": [common], "classpath": [guava]}]},
            {"name": "testkit", "dir": dir.join("platform/testkit"), "buildDir": dir.join("platform/testkit/build"),
             "sourceSets": [{"name": "main", "outputDirs": [testkit], "classpath": [common]}]}
        ]);
        let import = convert(serde_json::from_value(json).unwrap());
        let graph = base_db::ProjectGraph {
            modules: import.modules,
            libraries: import.libraries,
            jdk: None,
        };
        let runtime = crate::runtime_class_path(&graph, ModuleId(0), false);
        assert_eq!(runtime.output_dirs, std::slice::from_ref(&app_main));
        assert_eq!(
            runtime.entries,
            [
                app_main.clone(),
                common.clone(),
                gson.clone(),
                guava.clone()
            ]
        );
        let test = crate::runtime_class_path(&graph, ModuleId(0), true);
        assert_eq!(test.output_dirs, [app_test.clone(), app_main.clone()]);
        assert_eq!(
            test.entries,
            [
                app_test,
                app_main,
                common.clone(),
                gson,
                testkit,
                junit,
                guava.clone()
            ]
        );
        // 被包含的构建里的模块自己的类路径
        assert_eq!(
            crate::runtime_class_path(&graph, ModuleId(1), false).entries,
            [common, guava]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_composite_build_model() {
        let dir = std::env::temp_dir().join(format!("ja-gradle-composite-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let gson = dir.join(
            "caches/modules-2/files-2.1/com.google.code.gson/gson/2.11.0/abc/gson-2.11.0.jar",
        );
        let local = dir.join("app/libs/local.jar");
        for jar in [&gson, &local] {
            std::fs::create_dir_all(jar.parent().unwrap()).unwrap();
            std::fs::write(jar, "").unwrap();
        }
        let d = |path: &str| dir.join(path).display().to_string();
        // 根构建 app，被包含的构建 platform（common、testkit），以及 buildSrc
        let json = serde_json::json!([
            {"name": "app", "group": "", "dir": d("app"), "buildDir": d("app/build"), "sourceSets": [
                {"name": "main", "srcDirs": [], "outputDirs": [d("app/build/classes/java/main")],
                 "classpath": [d("platform/common/build/classes/java/main"), gson, local],
                 "coordinates": {gson.display().to_string(): "com.google.code.gson:gson:2.11.0"},
                 "unresolved": ["com.acme.users:api"]},
                {"name": "test", "srcDirs": [], "outputDirs": [d("app/build/classes/java/test")],
                 "classpath": [d("app/build/classes/java/main"), d("platform/testkit/build/classes/java/main"),
                               d("platform/common/build/classes/java/main")],
                 "unresolved": ["com.acme.users:api", "com.acme.users:testkit"]}]},
            {"name": "common", "group": "com.acme.platform", "dir": d("platform/common"),
             "buildDir": d("platform/common/build"), "sourceSets": [
                {"name": "main", "srcDirs": [], "classpath": [gson],
                 "outputDirs": [d("platform/common/build/classes/java/main")]}]},
            {"name": "testkit", "group": "com.acme.platform", "dir": d("platform/testkit"),
             "buildDir": d("platform/testkit/build"), "sourceSets": [
                {"name": "main", "srcDirs": [], "classpath": [d("platform/common/build/classes/java/main")],
                 "outputDirs": [d("platform/testkit/build/classes/java/main")]}]},
            {"name": "buildSrc", "group": "com.acme", "dir": d("app/buildSrc"), "buildDir": d("app/buildSrc/build"),
             "buildSrc": true, "sourceSets": []}
        ]);
        let projects: Vec<GradleProject> = serde_json::from_value(json).unwrap();
        let import = convert(projects);
        let _ = std::fs::remove_dir_all(&dir);
        let dep = |target, scope| Dependency { target, scope };
        assert_eq!(
            import.modules[0].dependencies,
            vec![
                dep(DependencyTarget::Module(ModuleId(1)), Scope::Compile),
                dep(DependencyTarget::Library(LibraryId(0)), Scope::Compile),
                dep(DependencyTarget::Library(LibraryId(1)), Scope::Compile),
                dep(DependencyTarget::Module(ModuleId(2)), Scope::Test),
            ]
        );
        // 有坐标的构件按坐标命名（Gradle 缓存里的路径也能认出坐标），其余按文件名
        let names: Vec<&str> = import.libraries.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["com.google.code.gson:gson:2.11.0", "local.jar"]);
        assert_eq!(
            cache_coordinates(&gson).as_deref(),
            Some("com.google.code.gson:gson:2.11.0")
        );
        // 没有 group 的工程和 buildSrc 不参与按坐标链接
        assert_eq!(
            import.coordinates,
            vec![
                (
                    ModuleId(1),
                    "com.acme.platform".to_owned(),
                    "common".to_owned()
                ),
                (
                    ModuleId(2),
                    "com.acme.platform".to_owned(),
                    "testkit".to_owned()
                ),
            ]
        );
        // 解析不到的依赖：main 和 test 都有的算 Compile
        let unresolved: Vec<(String, Scope)> = import
            .unresolved
            .iter()
            .map(|d| (format!("{}:{}", d.group, d.artifact), d.scope))
            .collect();
        assert_eq!(
            unresolved,
            [
                ("com.acme.users:api".to_owned(), Scope::Compile),
                ("com.acme.users:testkit".to_owned(), Scope::Test),
            ]
        );
    }

    #[test]
    fn included_builds_are_watched() {
        let dir = std::env::temp_dir().join(format!("ja-gradle-include-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["app", "platform", "tools/gen"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        std::fs::write(
            dir.join("app/settings.gradle"),
            "rootProject.name = 'app'\nincludeBuild '../platform'\nincludeBuild(\"../tools/gen\") { }\nincludeBuild '../missing'\n",
        )
        .unwrap();
        std::fs::write(dir.join("platform/settings.gradle.kts"), "").unwrap();
        std::fs::write(dir.join("tools/gen/build.gradle"), "").unwrap();
        let app = dir.join("app");
        let real = |path: &str| crate::canonicalize(&dir.join(path)).unwrap();
        assert_eq!(
            included_builds(&app),
            vec![real("platform"), real("tools/gen")]
        );
        let files = build_files(&app);
        assert!(
            files.contains(&real("platform/settings.gradle.kts")),
            "{files:?}"
        );
        assert!(files.contains(&real("tools/gen/build.gradle")), "{files:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
