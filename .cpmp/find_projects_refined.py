
import os
import json

def get_language(root, files):
    if 'Cargo.toml' in files: return 'rust'
    if 'package.json' in files: return 'node'
    if 'go.mod' in files: return 'go'
    if 'requirements.txt' in files: return 'python'
    if 'pom.xml' in files: return 'java'
    return 'unknown'

def find_projects(start_dir):
    projects = []
    marker_files = {'Cargo.toml', 'package.json', 'go.mod', 'requirements.txt', 'pom.xml'}
    exclude_dirs = {'.git', 'node_modules', 'target', 'venv', 'build', 'dist', '.cache', '.claude', '.cpmp', 'Library', 'Applications'}
    
    for root, dirs, files in os.walk(start_dir):
        # Modify dirs in-place to exclude
        dirs[:] = [d for d in dirs if d not in exclude_dirs]
        
        for file in files:
            if file in marker_files:
                projects.append({
                    "path": root,
                    "language": get_language(root, files),
                    "root": root
                })
                # Once we find a marker, we can stop searching this directory
                break
    return projects

projects = find_projects('/Users/sac/')
# Sort by path
projects.sort(key=lambda x: x['path'])
with open('/Users/sac/capability-map/.cpmp/portfolio-manifest.json', 'w') as f:
    json.dump({"projects": projects}, f, indent=2)
print(f"Found {len(projects)} projects.")
