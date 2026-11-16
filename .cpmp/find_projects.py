
import os
import json

def find_projects(start_dir):
    projects = set()
    marker_files = {'Cargo.toml', 'package.json', 'go.mod', 'requirements.txt', 'pom.xml'}
    exclude_dirs = {'.git', 'node_modules', 'target', 'venv', 'build', 'dist', '.cache', '.claude', '.cpmp', 'Library'}
    
    for root, dirs, files in os.walk(start_dir):
        # Modify dirs in-place to exclude
        dirs[:] = [d for d in dirs if d not in exclude_dirs]
        
        for file in files:
            if file in marker_files:
                projects.add(root)
                # Once we find a marker, we can stop searching this directory
                break
    return list(projects)

projects = find_projects('/Users/sac/')
with open('/Users/sac/capability-map/.cpmp/project_roots.json', 'w') as f:
    json.dump(projects, f, indent=2)
print(f"Found {len(projects)} projects.")
