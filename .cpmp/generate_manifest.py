
import json
import os

def get_language(filename):
    if filename == 'Cargo.toml': return 'rust'
    if filename == 'package.json': return 'node'
    if filename == 'go.mod': return 'go'
    if filename == 'requirements.txt': return 'python'
    if filename == 'pom.xml': return 'java'
    return 'unknown'

projects = []
with open('/Users/sac/capability-map/.cpmp/unique_project_files.txt', 'r') as f:
    for line in f:
        file_path = line.strip()
        root = os.path.dirname(file_path)
        filename = os.path.basename(file_path)
        projects.append({
            "path": root,
            "language": get_language(filename),
            "root": root
        })

# Sort and write
projects.sort(key=lambda x: x['path'])
with open('/Users/sac/capability-map/.cpmp/portfolio-manifest.json', 'w') as f:
    json.dump({"projects": projects}, f, indent=2)
print(f"Generated manifest with {len(projects)} projects.")
